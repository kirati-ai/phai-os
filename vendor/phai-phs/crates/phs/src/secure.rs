//! What keeps a site safe by default (docs/blueprint.md 6, ร3): random tokens, CSRF on every
//! form, sessions in a cookie that scripts cannot read, and passwords kept only as a slow hash.
//!
//! - CSRF: a token in the cookie `phs_csrf` (HttpOnly, SameSite=Lax) and the same token in every
//!   `<form method="post">` (phs-compile puts `<input type="hidden" name="_csrf">` in for you).
//!   A POST, PUT, PATCH or DELETE to a page or API passes only when the token sent (field
//!   `_csrf` or header `X-CSRF-Token`) is the cookie's, its `Origin` (if any) is this site's,
//!   and `Sec-Fetch-Site` (if any) is not `cross-site`. A route that other programs post to
//!   says so in its `.rs`: `pub const CSRF: bool = false;`.
//! - Sessions: the cookie `phs_session` holds only a random id (32 bytes); what is kept is in
//!   the server's memory, cleared when idle past [`Sessions::idle`] and never more than
//!   [`Sessions::max`] at once. A restart logs everyone out.
//! - Passwords: SHA-512-crypt (phai-crypto) with 100,000 rounds and a random salt.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Random bytes from the kernel: getrandom(2) on Linux (no file descriptor needed, so a process
/// out of descriptors still gets them), RtlGenRandom on Windows, /dev/urandom elsewhere
/// (phai-os's phai-sys). Stops the program when the kernel cannot give them: a session, a CSRF
/// token or a signing key made from anything weaker would be guessable, which is worse than not
/// running (the audit of 2026-12-12: this once fell back to SipHash in silence).
pub fn random(out: &mut [u8]) {
    if let Err(e) = phai_sys::random::fill(out) {
        panic!("phs: no random bytes from the kernel ({e}): refusing to go on with predictable ones");
    }
}

/// A new token: 32 random bytes as 64 hex digits.
pub fn token() -> String {
    let mut b = [0u8; 32];
    random(&mut b);
    phai_crypto::hex(&b)
}

/// A token as [`token`] makes them: 64 lower-case hex digits, nothing else.
pub fn is_token(t: &str) -> bool {
    t.len() == 64 && t.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Equal, in a time that does not tell how much of it matched.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub const CSRF_COOKIE: &str = "phs_csrf";
pub const CSRF_FIELD: &str = "_csrf";
pub const SESSION_COOKIE: &str = "phs_session";

/// A cookie set by phs: whole path, HttpOnly, SameSite=Lax; Secure when the site is reached
/// over HTTPS (or behind a web server that says so).
/// The name a PHS cookie goes by: over HTTPS with `__Host-` before it, which a browser keeps
/// only when this very host set it over HTTPS with `Path=/` and no `Domain`, so a neighbour (a
/// subdomain, a page over plain HTTP) cannot plant one (RFC 6265bis 4.1.3.2). Over HTTPS only
/// that name is read: a plain one there may have been planted.
pub fn cookie_name(base: &str, https: bool) -> String {
    if https {
        format!("__Host-{base}")
    } else {
        base.to_string()
    }
}

pub fn cookie(name: &str, value: &str, secure: bool, max_age: Option<u64>) -> String {
    let mut c = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax");
    if secure {
        c.push_str("; Secure");
    }
    if let Some(s) = max_age {
        c.push_str(&format!("; Max-Age={s}"));
    }
    c
}

/// Why a request that changes something was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    CrossSite,
    OtherOrigin,
    NoToken,
    WrongToken,
}

impl Refusal {
    pub fn th(&self) -> &'static str {
        match self {
            Refusal::CrossSite | Refusal::OtherOrigin => "คำขอนี้มาจากเว็บอื่น จึงไม่รับ",
            Refusal::NoToken | Refusal::WrongToken => "ฟอร์มนี้หมดอายุแล้ว เปิดหน้าใหม่แล้วส่งอีกครั้ง",
        }
    }
    pub fn en(&self) -> &'static str {
        match self {
            Refusal::CrossSite => "sent from another site (Sec-Fetch-Site: cross-site)",
            Refusal::OtherOrigin => "sent from another origin",
            Refusal::NoToken => "no CSRF token: open the page again and send it again",
            Refusal::WrongToken => "the CSRF token does not match: open the page again and send it again",
        }
    }
}

/// The check before a POST, PUT, PATCH or DELETE runs: the browser's own word first
/// (`Sec-Fetch-Site`, `Origin`), then the token, against the cookie.
pub fn check_csrf(http: &phai_http::Request, form: &[(String, String)]) -> Result<(), Refusal> {
    let cookie = check_origin(http)?;
    let sent = http
        .header("x-csrf-token")
        .map(str::to_string)
        .or_else(|| form.iter().find(|(k, _)| k == CSRF_FIELD).map(|(_, v)| v.clone()));
    match sent {
        None => Err(Refusal::NoToken),
        Some(t) if same(t.trim(), &cookie) => Ok(()),
        Some(_) => Err(Refusal::WrongToken),
    }
}

/// The part of the check that needs only the request's head: not sent from another site
/// (`Sec-Fetch-Site`, `Origin` against `Host`), and the visitor's CSRF cookie there. It runs
/// before the body is read into a form, so a request from elsewhere never writes a file
/// (docs/blueprint.md 6.1 lesson 1). Gives the cookie's token.
pub fn check_origin(http: &phai_http::Request) -> Result<String, Refusal> {
    if http.header("sec-fetch-site").is_some_and(|s| s.trim().eq_ignore_ascii_case("cross-site")) {
        return Err(Refusal::CrossSite);
    }
    if let Some(origin) = http.header("origin") {
        let host = http.header("host").unwrap_or("");
        let from = origin.trim().split_once("://").map(|(_, h)| h.trim_end_matches('/')).unwrap_or("");
        if from.is_empty() || !from.eq_ignore_ascii_case(host.trim()) {
            return Err(Refusal::OtherOrigin);
        }
    }
    http.cookie(&cookie_name(CSRF_COOKIE, is_https(http))).filter(|c| is_token(c)).map(|c| c.to_string()).ok_or(Refusal::NoToken)
}

/// Makes `dir` (and what leads to it) and leaves it to the site's own user only (0700 on unix):
/// sessions and uploads are no one else's to read on a shared machine. A link in its place is
/// refused: someone else could have left one in a shared folder (`/tmp`) leading to theirs.
pub fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    if !std::fs::symlink_metadata(dir)?.file_type().is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{}: a link, not a folder", dir.display())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A new file only the site's own user may read or write (0600 on unix), failing if it is there.
pub fn private_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

/// Whether `inner` is `outer` or inside it, by where each really is (links followed); a folder
/// not made yet is judged by its nearest parent that is there.
pub fn is_within(inner: &std::path::Path, outer: &std::path::Path) -> bool {
    // part by part from the start: each step's real place while it is there (links followed, `..`
    // taken where it really leads), then the parts not made yet as they read
    let real = |p: &std::path::Path| {
        use std::path::Component;
        let mut out = std::path::PathBuf::new();
        let mut there = true;
        for c in p.components() {
            match c {
                Component::CurDir => continue,
                Component::ParentDir if !there => {
                    out.pop();
                }
                Component::Prefix(_) | Component::RootDir => {
                    out.push(c);
                    continue;
                }
                _ => out.push(c),
            }
            // tried again at every step: a `..` back to a place that is there is followed for real
            match out.canonicalize() {
                Ok(r) => {
                    out = r;
                    there = true;
                }
                Err(_) => there = false,
            }
        }
        Some(out)
    };
    match (real(inner), real(outer)) {
        (Some(i), Some(o)) => i.starts_with(o),
        _ => false,
    }
}

/// Whether the request reached the site over HTTPS: phs's own TLS later, or the web server in
/// front saying so (`X-Forwarded-Proto: https`, or FastCGI's `HTTPS=on`).
pub fn is_https(http: &phai_http::Request) -> bool {
    http.header("x-forwarded-proto").is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
}

struct Entry {
    values: Vec<(String, String)>,
    last: Instant,
}

/// The most a session's values take together (64 KiB).
pub const SESSION_MOST: usize = 64 * 1024;

/// Where sessions are kept.
enum Store {
    /// In this process only (tests, or no folder could be made).
    Memory(Mutex<HashMap<String, Entry>>),
    /// One file a session in a folder (`$PHS_DATA/.sessions`): a restart, or the new version of a
    /// site started beside the old by `phs serve`, keeps everyone logged in. The file's time is
    /// its last use; its name is the id (64 hex digits, checked, so never a path).
    Dir(std::path::PathBuf),
}

/// The sessions of a running site.
pub struct Sessions {
    store: Store,
    /// A session not used for this long is gone.
    pub idle: Duration,
    /// The most sessions kept at once; past it the one unused the longest goes.
    pub max: usize,
    /// Files in the folder, as last counted (a new session past `max` sweeps first).
    count: Mutex<usize>,
}

fn encode(values: &[(String, String)]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('=', "\\e");
    values.iter().map(|(k, v)| format!("{}={}\n", esc(k), esc(v))).collect()
}

fn decode(text: &str) -> Vec<(String, String)> {
    let un = |s: &str| {
        let mut out = String::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c == '\\' {
                match it.next() {
                    Some('n') => out.push('\n'),
                    Some('e') => out.push('='),
                    Some(o) => out.push(o),
                    None => {}
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    // every line ends with \n as `encode` writes it: a last line without one is a write cut off
    // (a crash before the disk had it all), and a value cut short is never taken
    // (`user=admin2` must not become `user=admin`)
    let whole = match text.rfind('\n') {
        Some(i) => &text[..=i],
        None => "",
    };
    whole.lines().filter_map(|l| l.split_once('=').map(|(k, v)| (un(k), un(v)))).collect()
}

impl Sessions {
    /// Sessions in this process's memory.
    pub fn new(idle: Duration, max: usize) -> Sessions {
        Sessions { store: Store::Memory(Mutex::new(HashMap::new())), idle, max: max.max(1), count: Mutex::new(0) }
    }

    /// Sessions as files in `dir`, made if needed; in memory if it cannot be.
    pub fn in_dir(dir: impl Into<std::path::PathBuf>, idle: Duration, max: usize) -> Sessions {
        let dir = dir.into();
        if private_dir(&dir).is_err() {
            eprintln!("phs: {}: ทำโฟลเดอร์ของ session ไม่ได้ เก็บในหน่วยความจำแทน / sessions kept in memory", dir.display());
            return Sessions::new(idle, max);
        }
        let s = Sessions { store: Store::Dir(dir), idle, max: max.max(1), count: Mutex::new(0) };
        s.sweep();
        s
    }

    fn map(m: &Mutex<HashMap<String, Entry>>) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The session's values, if it is still there; using it keeps it alive.
    pub fn get(&self, id: &str) -> Option<Vec<(String, String)>> {
        if !is_token(id) {
            return None;
        }
        match &self.store {
            Store::Memory(m) => {
                let mut m = Self::map(m);
                let e = m.get_mut(id)?;
                if e.last.elapsed() > self.idle {
                    m.remove(id);
                    return None;
                }
                e.last = Instant::now();
                Some(e.values.clone())
            }
            Store::Dir(d) => {
                let path = d.join(id);
                // read only: a handle open for writing would stop another request's rename over
                // this file on Windows (the audit of 2026-12-12)
                let f = std::fs::File::open(&path).ok()?;
                let age = f.metadata().ok()?.modified().ok()?.elapsed().unwrap_or_default();
                if age > self.idle {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return None;
                }
                // used now: its time moves on, only when it has been a while (fewer writes)
                if age > Duration::from_secs(60) {
                    if let Ok(w) = std::fs::File::options().write(true).open(&path) {
                        let _ = w.set_modified(std::time::SystemTime::now());
                    }
                }
                let mut text = String::new();
                std::io::Read::read_to_string(&mut &f, &mut text).ok()?;
                Some(decode(&text))
            }
        }
    }

    /// Keeps `values` under `id`, making the session if it is not there. Values over
    /// [`SESSION_MOST`] together are not kept (said in the log): a session is for a few names, not
    /// for what a visitor uploads.
    pub fn put(&self, id: &str, values: Vec<(String, String)>) {
        if !is_token(id) {
            return;
        }
        let size: usize = values.iter().map(|(k, v)| k.len() + v.len() + 2).sum();
        if size > SESSION_MOST {
            eprintln!("phs: session values over {} KiB not kept ({size} bytes)", SESSION_MOST >> 10);
            return;
        }
        match &self.store {
            Store::Memory(m) => {
                let mut m = Self::map(m);
                if !m.contains_key(id) && m.len() >= self.max {
                    m.retain(|_, e| e.last.elapsed() <= self.idle);
                    if m.len() >= self.max {
                        // a tenth at once, oldest first, so the next ones do not each walk the map
                        let mut old: Vec<(Instant, String)> = m.iter().map(|(k, e)| (e.last, k.clone())).collect();
                        old.sort();
                        for (_, k) in old.into_iter().take((self.max / 10).max(1)) {
                            m.remove(&k);
                        }
                    }
                }
                m.insert(id.to_string(), Entry { values, last: Instant::now() });
            }
            Store::Dir(d) => {
                let path = d.join(id);
                if !path.exists() {
                    let mut count = self.count.lock().unwrap_or_else(|e| e.into_inner());
                    *count += 1;
                    if *count > self.max {
                        drop(count);
                        self.sweep();
                        self.drop_oldest_past_max();
                    }
                }
                let tmp = d.join(format!("{id}.{}.tmp", token()));
                let written = private_file(&tmp).and_then(|mut f| std::io::Write::write_all(&mut f, encode(&values).as_bytes()));
                // Windows refuses a rename over a file another request has open for a moment: a few
                // short tries before the new values are given up
                let mut renamed = written.is_ok() && std::fs::rename(&tmp, &path).is_ok();
                for _ in 0..3 {
                    if renamed || written.is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    renamed = std::fs::rename(&tmp, &path).is_ok();
                }
                if !renamed {
                    eprintln!("phs: session not written ({})", if written.is_err() { "cannot write" } else { "cannot rename" });
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
    }

    fn files(d: &std::path::Path) -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
        std::fs::read_dir(d)
            .map(|r| {
                r.flatten()
                    .filter(|e| is_token(&e.file_name().to_string_lossy()))
                    .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn drop_oldest_past_max(&self) {
        if let Store::Dir(d) = &self.store {
            let mut files = Self::files(d);
            if files.len() >= self.max {
                files.sort_by_key(|(_, t)| *t);
                // a tenth at once, as guard.rs does: one at a time made every new session past the
                // limit read the whole folder again (work that grows as the square; the audit of 2026-12-12)
                let keep = self.max - (self.max / 10).max(1);
                let extra = files.len() + 1 - keep.min(files.len() + 1);
                for (p, _) in files.iter().take(extra) {
                    let _ = std::fs::remove_file(p);
                }
                *self.count.lock().unwrap_or_else(|e| e.into_inner()) = files.len() - extra + 1;
            }
        }
    }

    pub fn remove(&self, id: &str) {
        if !is_token(id) {
            return;
        }
        match &self.store {
            Store::Memory(m) => {
                Self::map(m).remove(id);
            }
            Store::Dir(d) => {
                let _ = std::fs::remove_file(d.join(id));
            }
        }
    }

    pub fn len(&self) -> usize {
        match &self.store {
            Store::Memory(m) => Self::map(m).len(),
            Store::Dir(d) => Self::files(d).len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops every session idle too long (and leftovers of writes cut off); the server calls it
    /// every minute.
    pub fn sweep(&self) {
        match &self.store {
            Store::Memory(m) => Self::map(m).retain(|_, e| e.last.elapsed() <= self.idle),
            Store::Dir(d) => {
                let mut left = 0;
                for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let age = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).unwrap_or_default();
                    if is_token(&name) {
                        if age > self.idle {
                            let _ = std::fs::remove_file(e.path());
                        } else {
                            left += 1;
                        }
                    } else if name.ends_with(".tmp") && age > Duration::from_secs(60) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
                *self.count.lock().unwrap_or_else(|e| e.into_inner()) = left;
            }
        }
    }
}

/// The longest password taken, in bytes (Thai is 3 bytes a letter: 85 Thai letters).
/// SHA-512-crypt hashes the password once per round: at 100,000 rounds 4,096 bytes was 18 s of
/// CPU for each try at a login form, 256 bytes is under 1 s (Fable's review F-07, 2026-12-13;
/// OpenSSH stops at 1,024). A hash made before of a longer password no longer verifies.
pub const MAX_PASSWORD: usize = 256;

/// The most rounds [`verify_password`] works through: phs makes 100,000, Linux's default is
/// 5,000; a hash saying 999,999,999 (written into the users' table by someone) would hold a
/// thread for hours (Fable's review F-07).
pub const MAX_ROUNDS: u32 = 1_000_000;

/// A password kept as SHA-512-crypt (`$6$rounds=100000$salt$hash`), as Linux keeps them; one
/// over [`MAX_PASSWORD`] bytes is refused at once. SHA-512-crypt's work grows as the square of
/// the length: a 1 MiB password from a form was days of CPU (the audit of 2026-12-12, v2 HIGH-02).
pub fn try_hash_password(password: &str) -> Result<String, &'static str> {
    if password.len() > MAX_PASSWORD {
        return Err("รหัสผ่านยาวเกิน 256 ไบต์ / the password is over 256 bytes");
    }
    let mut salt = [0u8; 16];
    random(&mut salt);
    Ok(phai_crypto::shacrypt::sha512_crypt(password.as_bytes(), phai_crypto::shacrypt::salt(&salt).as_bytes(), Some(100_000)))
}

/// [`try_hash_password`]; a password too long gives `!`, a hash nothing matches (as a locked
/// account in /etc/shadow), never a hash of part of it. A page that must say why uses
/// `try_hash_password`.
pub fn hash_password(password: &str) -> String {
    try_hash_password(password).unwrap_or_else(|why| {
        eprintln!("phs: {why}");
        "!".to_string()
    })
}

/// Whether `password` is the one `hash` was made from.
/// A password over [`MAX_PASSWORD`] bytes, or a hash of more than [`MAX_ROUNDS`] rounds, is
/// false at once.
pub fn verify_password(password: &str, hash: &str) -> bool {
    if password.len() > MAX_PASSWORD || rounds_of(hash).is_some_and(|r| r > MAX_ROUNDS) {
        return false;
    }
    phai_crypto::shacrypt::verify(password.as_bytes(), hash)
}

/// The rounds a `$6$rounds=N$` hash asks for (a number too big for u32 counts as u32::MAX).
fn rounds_of(hash: &str) -> Option<u32> {
    let n = hash.strip_prefix("$6$rounds=")?.split('$').next()?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(n.parse().unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(headers: &[(&str, &str)]) -> phai_http::Request {
        phai_http::Request {
            method: "POST".into(),
            target: "/buy".into(),
            path: "/buy".into(),
            query: String::new(),
            minor: 1,
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn tokens_are_random_and_whole() {
        let a = token();
        let b = token();
        assert!(is_token(&a) && is_token(&b) && a != b);
        assert!(!is_token(&a[1..]) && !is_token(&a.to_uppercase()) && !is_token(&format!("{}g", &a[1..])));
        assert!(same(&a, &a.clone()) && !same(&a, &b) && !same(&a, &a[..63]));
        let mut seen = std::collections::HashSet::new();
        for _ in 0..10_000 {
            assert!(seen.insert(token()));
        }
    }

    #[test]
    fn csrf_every_way_it_can_go() {
        let t = token();
        let ck = format!("{CSRF_COOKIE}={t}");
        let field = vec![(CSRF_FIELD.to_string(), t.clone())];
        let ok = [("host", "shop.example"), ("cookie", ck.as_str())];
        assert_eq!(check_csrf(&post(&ok), &field), Ok(()));
        // the header instead of the field (fetch from the page)
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("x-csrf-token", &t)]), &[]), Ok(()));
        // same origin said by the browser
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("origin", "https://shop.example"), ("sec-fetch-site", "same-origin")]), &field), Ok(()));
        // another site
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("sec-fetch-site", "cross-site")]), &field), Err(Refusal::CrossSite));
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("origin", "https://evil.example")]), &field), Err(Refusal::OtherOrigin));
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("origin", "https://shop.example.evil.example")]), &field), Err(Refusal::OtherOrigin));
        assert_eq!(check_csrf(&post(&[ok[0], ok[1], ("origin", "null")]), &field), Err(Refusal::OtherOrigin));
        // no cookie, a cookie that is not a token, no field, a wrong field
        assert_eq!(check_csrf(&post(&[ok[0]]), &field), Err(Refusal::NoToken));
        assert_eq!(check_csrf(&post(&[ok[0], ("cookie", "phs_csrf=")]), &[(CSRF_FIELD.into(), String::new())]), Err(Refusal::NoToken));
        assert_eq!(check_csrf(&post(&ok), &[]), Err(Refusal::NoToken));
        assert_eq!(check_csrf(&post(&ok), &[(CSRF_FIELD.into(), token())]), Err(Refusal::WrongToken));
    }

    #[test]
    fn sessions_end_and_never_pile_up() {
        let s = Sessions::new(Duration::from_millis(80), 1000);
        let (a, b) = (token(), token());
        s.put(&a, vec![("user".into(), "รุ่ง".into())]);
        assert_eq!(s.get(&a).unwrap()[0].1, "รุ่ง");
        std::thread::sleep(Duration::from_millis(120));
        assert!(s.get(&a).is_none(), "idle past its time");
        s.put(&b, Vec::new());
        std::thread::sleep(Duration::from_millis(120));
        s.sweep();
        assert!(s.is_empty(), "swept");
        // many more than max: the oldest go, never more than max
        let s = Sessions::new(Duration::from_secs(3600), 1000);
        let first = token();
        s.put(&first, Vec::new());
        let mut last = String::new();
        for _ in 0..5000 {
            last = token();
            s.put(&last, Vec::new());
        }
        // a tenth goes at once, so it stays between 900 and 1000 (the audit of 2026-12-12: one at
        // a time made every new one past the limit walk them all)
        assert!((900..=1000).contains(&s.len()), "{}", s.len());
        assert!(s.get(&first).is_none() && s.get(&last).is_some());
        assert!(s.get("not-a-token").is_none());
    }

    #[test]
    fn sessions_in_a_folder_outlive_the_process() {
        let d = std::env::temp_dir().join(format!("phs-sess-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (a, b) = (token(), token());
        {
            let s = Sessions::in_dir(&d, Duration::from_secs(3600), 3);
            s.put(&a, vec![("user".into(), "รุ่ง".into()), ("note".into(), "a=b\\c\nd".into())]);
            s.put(&b, Vec::new());
        }
        // another process (a restart, the new version beside the old) sees the same
        let s = Sessions::in_dir(&d, Duration::from_secs(3600), 3);
        assert_eq!(s.get(&a).unwrap(), vec![("user".into(), "รุ่ง".into()), ("note".into(), "a=b\\c\nd".into())]);
        assert_eq!(s.len(), 2);
        // never a path
        assert!(s.get("../secret").is_none());
        s.put("../../evil", Vec::new());
        assert!(!d.parent().unwrap().join("evil").exists());
        // past max: the oldest goes
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(20));
            s.put(&token(), Vec::new());
        }
        assert!(s.len() <= 3, "{}", s.len());
        // many past max in a folder: a tenth goes at once, never more than max
        let many = Sessions::in_dir(d.join("many"), Duration::from_secs(3600), 100);
        let t = std::time::Instant::now();
        for _ in 0..1000 {
            many.put(&token(), Vec::new());
        }
        let files = std::fs::read_dir(d.join("many")).unwrap().count();
        assert!((80..=100).contains(&files), "{files}");
        eprintln!("1000 sessions into a folder of at most 100: {:?}", t.elapsed());
        s.remove(&b);
        assert!(s.get(&b).is_none());
        // idle: gone
        let short = Sessions::in_dir(&d, Duration::from_millis(50), 100);
        let c = token();
        short.put(&c, Vec::new());
        std::thread::sleep(Duration::from_millis(1100));
        assert!(short.get(&c).is_none());
        short.sweep();
        assert!(short.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_session_cut_short_or_too_big_is_never_taken() {
        // the audit of 2026-12-12 (v3 MED-02): a file cut off mid-write could make `user=admin2`
        // read as `user=admin`; values without end filled the disk
        assert_eq!(decode("user=admin2\nrole=x\n"), vec![("user".into(), "admin2".into()), ("role".into(), "x".into())]);
        assert_eq!(decode("user=admin2\nrole=adm"), vec![("user".into(), "admin2".into())]);
        assert_eq!(decode("user=adm"), vec![]);
        let d = std::env::temp_dir().join(format!("phs-sess-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for s in [Sessions::new(Duration::from_secs(60), 10), Sessions::in_dir(&d, Duration::from_secs(60), 10)] {
            let id = token();
            s.put(&id, vec![("a".into(), "x".repeat(SESSION_MOST))]);
            assert!(s.get(&id).is_none(), "over 64 KiB: not kept");
            s.put(&id, vec![("a".into(), "x".repeat(1000))]);
            assert_eq!(s.get(&id).unwrap()[0].1.len(), 1000);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_private_folder_is_never_a_link() {
        let d = std::env::temp_dir().join(format!("phs-priv-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).unwrap();
        assert!(private_dir(&d.join("link")).is_err());
        assert!(private_dir(&d.join("real")).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn within_judges_real_places() {
        let d = std::env::temp_dir().join(format!("phs-within-{}", std::process::id()));
        std::fs::create_dir_all(d.join("public/x")).unwrap();
        assert!(is_within(&d.join("public/x"), &d.join("public")));
        assert!(is_within(&d.join("public/not-made/yet"), &d.join("public")), "a folder not made yet");
        assert!(is_within(&d.join("other/../public/x"), &d.join("public")), "a way round");
        assert!(!is_within(&d.join("public/not-made/../../data"), &d.join("public")), "out again through a folder not made");
        assert!(!is_within(&d.join("data"), &d.join("public")));
        assert!(!is_within(&d.join("public-2"), &d.join("public")), "a name that only starts the same");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_the_owners_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("phs-private-{}", std::process::id()));
        private_dir(&d.join("a")).unwrap();
        let f = d.join("a/f");
        drop(private_file(&f).unwrap());
        assert_eq!(std::fs::metadata(d.join("a")).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(private_file(&f).is_err(), "never over a file that is there");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn passwords() {
        let h = hash_password("ไผ่ไทย123");
        assert!(h.starts_with("$6$rounds=100000$"));
        assert!(verify_password("ไผ่ไทย123", &h));
        assert!(!verify_password("ไผ่ไทย124", &h));
        assert_ne!(h, hash_password("ไผ่ไทย123"), "a new salt each time");
        // the audit of 2026-12-12 (v2 HIGH-02): a password of 1 MiB is refused at once, not hashed
        let huge = "a".repeat(1 << 20);
        let t = Instant::now();
        assert!(try_hash_password(&huge).is_err());
        assert_eq!(hash_password(&huge), "!");
        assert!(!verify_password(&huge, "!") && !verify_password("", "!"));
        assert!(t.elapsed() < Duration::from_millis(100), "{:?}", t.elapsed());
        // up to the longest, as before: what verify_password has always taken
        assert!(try_hash_password(&"a".repeat(MAX_PASSWORD + 1)).is_err());
        // Fable's review F-07: a long password, or a hash of a billion rounds, is false at once
        let h = hash_password("ก".repeat(85).as_str());
        assert!(verify_password(&"ก".repeat(85), &h));
        let t = std::time::Instant::now();
        assert!(!verify_password(&"a".repeat(4096), &h));
        assert!(!verify_password("x", "$6$rounds=999999999$salt$hash"));
        assert!(!verify_password("x", "$6$rounds=99999999999999$salt$hash"));
        assert!(t.elapsed() < std::time::Duration::from_millis(100), "{:?}", t.elapsed());
    }
}
