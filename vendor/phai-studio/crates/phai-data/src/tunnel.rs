//! Phai Tunnel: a MySQL / MariaDB server reached through one PHP file on a web host, for hosts
//! that open no database port and give no SSH - most shared hosting. The program makes the file
//! ([`php_file`], with a key of its own, [`new_key`]); the person uploads it beside their site;
//! a [`crate::Connection`] with `tunnel` set to the file's address then works as a direct one:
//! each call is one HTTPS request, and the file runs it on the server with PHP's mysqli.
//!
//! Every request and every answer is sealed with the key: encrypted (HMAC-SHA256 as the
//! keystream, by the request's random nonce and the block's number) and signed (HMAC-SHA256),
//! so a web firewall reading request bodies sees no SQL, a changed or cut-off answer is caught,
//! and a request without the key is turned away. A request older than five minutes is refused
//! too. The address must be `https://` (TLS keeps the database's password and the rest from
//! the network), `http://` only for this computer, for tests.
//!
//! A transaction ([`Tx`]) cannot stay open between two requests: its writes are kept here and
//! sent together when it ends, run there in one transaction; a read inside it is answered by a
//! request that runs the writes so far and the read, then undoes them. When it ends, every read
//! is run again in the real transaction, and if one gives anything other than what it gave
//! before, nothing is kept ([`crate::SAVE_CONFLICT`]).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::wire::Result1;

type HmacSha256 = Hmac<Sha256>;

/// The PHP file, `{{KEY}}` where its key goes.
const PHP: &str = include_str!("tunnel.php");

/// The name the file is offered under.
pub const FILE_NAME: &str = "phai-tunnel.php";

/// The protocol's version, as the file and the program both say it.
const VERSION: &str = "1";

/// What an answer starts with, after anything the host wrote before the file ran.
const MARK: &[u8] = b"PHAITUN1";

/// An answer larger than this is refused rather than read into memory.
const MAX_ANSWER: usize = 1 << 30;

/// A transaction's reads send its writes again each time; past this many statements sent in all,
/// it is refused rather than let grow as the square of its length.
const MAX_REPLAYED: usize = 200_000;

/// A new key: 32 random bytes as 64 hex digits.
pub fn new_key() -> String {
    use rand::RngCore;
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex(&b)
}

/// The PHP file for `key` (from [`new_key`]).
pub fn php_file(key: &str) -> Result<String, String> {
    key_bytes(key)?;
    Ok(PHP.replace("{{KEY}}", key))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn key_bytes(key: &str) -> Result<[u8; 32], String> {
    let k = key.trim();
    if k.len() != 64 || !k.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return Err("The tunnel's key is 64 hex digits, as the program wrote it into the PHP file".into());
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&k[i * 2..i * 2 + 2], 16).unwrap_or(0);
    }
    Ok(out)
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC takes any key");
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

/// The two keys made from the file's: one to encrypt, one to sign.
struct Keys {
    enc: [u8; 32],
    mac: [u8; 32],
}

impl Keys {
    fn new(key: &[u8; 32]) -> Keys {
        Keys { enc: hmac(key, &[b"phai-tunnel enc"]), mac: hmac(key, &[b"phai-tunnel mac"]) }
    }

    /// `data` XORed with the keystream of direction `dir` (`q` the request, `r` the answer).
    fn xor(&self, dir: u8, nonce: &[u8; 16], data: &mut [u8]) {
        for (i, chunk) in data.chunks_mut(32).enumerate() {
            let block = (i as u64).to_be_bytes();
            let ks = hmac(&self.enc, &[&[dir], nonce, &block]);
            for (d, k) in chunk.iter_mut().zip(ks) {
                *d ^= k;
            }
        }
    }
}

/// Where the file is: its scheme, host, port and path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

fn local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "::1" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback())
}

/// The file's address, read: `https://host[:port]/path`; `http://` only for this computer.
pub fn parse_url(s: &str) -> Result<Url, String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let (tls, rest) = if lower.starts_with("https://") {
        (true, &s[8..])
    } else if lower.starts_with("http://") {
        (false, &s[7..])
    } else {
        return Err(format!("{s:?}: the tunnel's address starts with https://, as https://example.com/{FILE_NAME}"));
    };
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err("The tunnel's address takes no user or password before the host".into());
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let close = v6.find(']').ok_or("The tunnel's address has a [ without its ]")?;
        let after = &v6[close + 1..];
        (v6[..close].to_string(), after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() {
        return Err("The tunnel's address has no host".into());
    }
    let port = match port {
        Some(p) => p.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(|| format!("{p:?} is not a port"))?,
        None if tls => 443,
        None => 80,
    };
    if !tls && !local(&host) {
        return Err(format!("The tunnel's address must be https://{host}...: over http:// the database's password and data would cross the network readable by anyone on the way"));
    }
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    if path.bytes().any(|b| b <= b' ' || b == 0x7F) {
        return Err("The tunnel's address has spaces or control characters in its path: write them as %20".into());
    }
    Ok(Url { tls, host, port, path })
}

/// A token of the protocol: `<length>:<bytes>`, or `~` for NULL.
fn tok(out: &mut Vec<u8>, v: Option<&[u8]>) {
    match v {
        None => out.push(b'~'),
        Some(b) => {
            out.extend_from_slice(b.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(b);
        }
    }
}

fn tok_s(out: &mut Vec<u8>, v: &str) {
    tok(out, Some(v.as_bytes()));
}

fn max_tok(max: usize) -> String {
    if max >= i32::MAX as usize { "all".into() } else { max.to_string() }
}

/// The answer's frames, read.
struct Frames<'a> {
    b: &'a [u8],
    at: usize,
}

const CUT: &str = "The tunnel's answer was cut off: the PHP on the host stopped before it finished (its time or memory limit?)";

impl<'a> Frames<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let c = *self.b.get(self.at).ok_or(CUT)?;
        self.at += 1;
        Ok(c)
    }

    fn tok(&mut self) -> Result<Option<&'a [u8]>, String> {
        if self.b.get(self.at) == Some(&b'~') {
            self.at += 1;
            return Ok(None);
        }
        let colon = self.b[self.at.min(self.b.len())..].iter().take(12).position(|&c| c == b':').ok_or(CUT)?;
        let len: usize = std::str::from_utf8(&self.b[self.at..self.at + colon]).ok().and_then(|s| s.parse().ok()).ok_or("The tunnel's answer is damaged")?;
        let start = self.at + colon + 1;
        let end = start.checked_add(len).filter(|&e| e <= self.b.len()).ok_or(CUT)?;
        self.at = end;
        Ok(Some(&self.b[start..end]))
    }

    fn text(&mut self) -> Result<String, String> {
        Ok(self.tok()?.map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default())
    }

    fn number(&mut self) -> Result<u64, String> {
        self.text()?.parse().map_err(|_| "The tunnel's answer is damaged".to_string())
    }

    /// One value of a row: text as the server gave it; a prepared statement's DOUBLE (`d`) or
    /// FLOAT (`g`) written as the direct connection writes it.
    fn value(&mut self) -> Result<Option<String>, String> {
        match self.b.get(self.at) {
            Some(b'd') | Some(b'g') => {
                let single = self.byte()? == b'g';
                let t = self.text()?;
                let v: f64 = t.parse().map_err(|_| format!("The tunnel's answer has {t:?} for a number"))?;
                Ok(Some(if single { (v as f32).to_string() } else { v.to_string() }))
            }
            _ => Ok(self.tok()?.map(|b| String::from_utf8_lossy(b).to_string())),
        }
    }
}

/// What an answer held: the server's version, the results, and a read's digest.
#[derive(Debug, Default)]
struct Answer {
    version: String,
    results: Vec<(Result1, bool)>,
    digest: Option<String>,
}

/// The error a server's words make, as the direct connection's: `(1045) Access denied ...`;
/// the tunnel's own words as they are.
fn error_text(code: &str, state: &str, message: &str) -> String {
    if state == "PT001" {
        return format!("{}\n({message}, over the tunnel)", crate::SAVE_CONFLICT);
    }
    if code == "0" || code.is_empty() {
        return format!("The tunnel: {message}");
    }
    format!("({code}) {message}")
}

fn read_frames(plain: &[u8]) -> Result<Answer, String> {
    let mut f = Frames { b: plain, at: 0 };
    let mut a = Answer::default();
    let mut current: Option<Result1> = None;
    loop {
        match f.byte()? {
            b'H' => a.version = f.text()?,
            b'C' => {
                let n = f.number()? as usize;
                if n > 65_536 {
                    return Err("The tunnel's answer is damaged".into());
                }
                let mut r = Result1::default();
                for _ in 0..n {
                    r.columns.push(f.text()?);
                }
                current = Some(r);
            }
            b'R' => {
                let r = current.as_mut().ok_or("The tunnel's answer is damaged")?;
                let mut row = Vec::with_capacity(r.columns.len());
                for _ in 0..r.columns.len() {
                    row.push(f.value()?);
                }
                r.rows.push(row);
            }
            b'D' => {
                let cut = f.text()? == "1";
                a.results.push((current.take().ok_or("The tunnel's answer is damaged")?, cut));
            }
            b'A' => {
                let affected = f.number()?;
                a.results.push((Result1 { affected, ..Default::default() }, false));
            }
            b'G' => a.digest = Some(f.text()?),
            b'E' => {
                let (code, state, message) = (f.text()?, f.text()?, f.text()?);
                return Err(error_text(&code, &state, &message));
            }
            b'Z' => return Ok(a),
            _ => return Err("The tunnel's answer is damaged".into()),
        }
    }
}

/// Words a web server or PHP wrote instead of an answer, short: tags taken out.
fn words(b: &[u8]) -> String {
    let t = String::from_utf8_lossy(&b[..b.len().min(4096)]);
    let mut out = String::new();
    let mut in_tag = false;
    for c in t.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > 300 { format!("{}...", out.chars().take(300).collect::<String>()) } else { out }
}

/// An HTTP response's status and body (chunked transfer undone).
fn http_body(raw: &[u8]) -> Result<(u16, Vec<u8>, Option<String>), String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("The tunnel's host gave no HTTP answer")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).ok_or("The tunnel's host gave no HTTP answer")?;
    let (mut chunked, mut length, mut location) = (false, None, None);
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "transfer-encoding" => chunked = v.to_ascii_lowercase().contains("chunked"),
                "content-length" => length = v.parse::<usize>().ok(),
                "location" => location = Some(v.to_string()),
                _ => {}
            }
        }
    }
    let body = &raw[end + 4..];
    let body = if chunked {
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            let nl = body[at..].windows(2).position(|w| w == b"\r\n").ok_or(CUT)?;
            let size_text = String::from_utf8_lossy(&body[at..at + nl]);
            let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "The tunnel's host sent a damaged answer")?;
            at += nl + 2;
            if size == 0 {
                break;
            }
            let chunk = body.get(at..at + size).ok_or(CUT)?;
            out.extend_from_slice(chunk);
            at += size + 2;
        }
        out
    } else {
        match length {
            Some(n) => body.get(..n).ok_or(CUT)?.to_vec(),
            None => body.to_vec(),
        }
    };
    Ok((status, body, location))
}

/// A connection through the tunnel: what each request needs. Nothing is held open; each call is
/// a request of its own.
pub struct Conn {
    url: Url,
    keys: Keys,
    trust_cert: bool,
    /// The login, as the request's tokens.
    login: Vec<u8>,
    pub server_version: String,
}

/// What the tunnel needs to reach the database: the file's address and key, and the login the
/// file uses on the host.
pub struct Login<'a> {
    pub url: &'a str,
    pub key: &'a str,
    pub trust_cert: bool,
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub password: &'a str,
    pub database: Option<&'a str>,
}

impl Conn {
    /// The connection made ready; nothing is sent until it is used ([`Conn::hello`] to try it).
    pub fn new(l: &Login) -> Result<Conn, String> {
        let url = parse_url(l.url)?;
        let keys = Keys::new(&key_bytes(l.key)?);
        let mut login = Vec::new();
        tok_s(&mut login, l.host);
        tok_s(&mut login, &l.port.to_string());
        tok_s(&mut login, l.user);
        tok_s(&mut login, l.password);
        tok(&mut login, l.database.filter(|d| !d.is_empty()).map(str::as_bytes));
        Ok(Conn { url, keys, trust_cert: l.trust_cert, login, server_version: String::new() })
    }

    /// One request: `action` and what follows it; the answer read.
    fn call(&mut self, action: &str, args: &[u8]) -> Result<Answer, String> {
        let mut plain = Vec::with_capacity(args.len() + self.login.len() + 16);
        tok_s(&mut plain, VERSION);
        tok_s(&mut plain, action);
        plain.extend_from_slice(&self.login);
        plain.extend_from_slice(args);
        let mut nonce = [0u8; 16];
        {
            use rand::RngCore;
            rand::rngs::OsRng.fill_bytes(&mut nonce);
        }
        self.keys.xor(b'q', &nonce, &mut plain);
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0).to_string();
        let sig = hmac(&self.keys.mac, &[b"q", ts.as_bytes(), b"\n", &nonce, &plain]);
        let header = format!("1.{ts}.{}.{}", hex(&nonce), hex(&sig));
        let raw = self.post(&header, &plain)?;
        let (status, body, location) = http_body(&raw)?;
        let a = self.open(&nonce, status, &body, location)?;
        if !a.version.is_empty() {
            self.server_version = a.version.clone();
        }
        Ok(a)
    }

    /// The answer's body unsealed: checked, decrypted, read.
    fn open(&self, nonce: &[u8; 16], status: u16, body: &[u8], location: Option<String>) -> Result<Answer, String> {
        let Some(at) = body.windows(MARK.len()).position(|w| w == MARK) else {
            let said = words(body);
            return Err(match status {
                200 if said.is_empty() => "The tunnel's address answered with nothing: is it the phai-tunnel.php the program made?".into(),
                200 => format!("This address does not answer as a Phai Tunnel: {said}"),
                301 | 302 | 303 | 307 | 308 => format!("The tunnel's address moved ({status}) to {}: use that address", location.unwrap_or_default()),
                404 => format!("No {FILE_NAME} at this address (404): upload the file there, or correct the address"),
                _ if said.starts_with("phai-tunnel:") => format!("The tunnel ({status}): {}", said.trim_start_matches("phai-tunnel:").trim()),
                401 | 403 | 406 => format!("The host turned the request away ({status}) before the tunnel saw it - a web firewall? {said}"),
                _ => format!("The tunnel's host answered {status}: {said}"),
            });
        };
        let sealed = &body[at + MARK.len()..];
        if sealed.len() < 32 {
            return Err(CUT.into());
        }
        let (ct, tag) = sealed.split_at(sealed.len() - 32);
        let want = hmac(&self.keys.mac, &[b"r", nonce, ct]);
        if want.as_slice() != tag {
            let said = words(sealed);
            let why = if said.contains("Fatal error") || said.contains("memory") { format!(": {said}") } else { String::new() };
            return Err(format!("The tunnel's answer was cut off or changed on the way{why}"));
        }
        let mut plain = ct.to_vec();
        self.keys.xor(b'r', nonce, &mut plain);
        read_frames(&plain)
    }

    fn post(&self, header: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        let io = |e: std::io::Error| format!("The tunnel's host {}: {e}", self.url.host);
        let addr = (self.url.host.as_str(), self.url.port).to_socket_addrs().map_err(io)?.next().ok_or_else(|| format!("{} not found", self.url.host))?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(io)?;
        tcp.set_read_timeout(Some(Duration::from_secs(300))).map_err(io)?;
        tcp.set_write_timeout(Some(Duration::from_secs(60))).map_err(io)?;
        let host = if self.url.host.contains(':') { format!("[{}]", self.url.host) } else { self.url.host.clone() };
        let host = if self.url.port == if self.url.tls { 443 } else { 80 } { host } else { format!("{host}:{}", self.url.port) };
        let mut req = format!(
            "POST {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tunnel/1\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nX-Phai-Tunnel: {header}\r\nConnection: close\r\n\r\n",
            self.url.path,
            body.len()
        )
        .into_bytes();
        req.extend_from_slice(body);
        let mut raw = Vec::new();
        let read = |s: &mut dyn Read, raw: &mut Vec<u8>| -> Result<(), String> {
            let mut buf = [0u8; 65536];
            loop {
                match s.read(&mut buf) {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        raw.extend_from_slice(&buf[..n]);
                        if raw.len() > MAX_ANSWER {
                            return Err("The tunnel's answer is larger than 1 GB: ask for fewer rows".into());
                        }
                    }
                    // A TLS host that closes without its close_notify: what came is all there is.
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof || e.kind() == std::io::ErrorKind::ConnectionAborted || e.kind() == std::io::ErrorKind::ConnectionReset => return Ok(()),
                    Err(e) => return Err(format!("The tunnel's host {}: {e}", self.url.host)),
                }
            }
        };
        if self.url.tls {
            let mut s = crate::tls::connect(&self.url.host, tcp, self.trust_cert, false).map_err(|e| format!("The tunnel's host {}: TLS: {e}", self.url.host))?;
            s.write_all(&req).map_err(io)?;
            read(&mut s, &mut raw)?;
        } else {
            let mut s = tcp;
            s.write_all(&req).map_err(io)?;
            read(&mut s, &mut raw)?;
        }
        Ok(raw)
    }

    /// The server tried: logged in, its version.
    pub fn hello(&mut self) -> Result<String, String> {
        self.call("hello", &[])?;
        Ok(self.server_version.clone())
    }

    /// SQL as text, one statement or several: every result, at most `max` rows of each.
    pub fn query(&mut self, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut args = Vec::new();
        tok_s(&mut args, &max_tok(max));
        tok_s(&mut args, sql);
        Ok(self.call("query", &args)?.results)
    }

    /// One statement with `?` marks, its values apart from it.
    pub fn execute(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let mut args = Vec::new();
        tok_s(&mut args, &max_tok(max));
        tok_s(&mut args, sql);
        params_tok(&mut args, params);
        self.call("execute", &args)?.results.into_iter().next().ok_or_else(|| "The tunnel's answer has no result".to_string())
    }
}

fn params_tok(out: &mut Vec<u8>, params: &[Option<&str>]) {
    tok_s(out, &params.len().to_string());
    for p in params {
        tok(out, p.map(str::as_bytes));
    }
}

/// The first word of a statement, past spaces and comments, in capitals.
fn first_word(sql: &str) -> String {
    let mut s = sql;
    loop {
        s = s.trim_start();
        if let Some(r) = s.strip_prefix("/*") {
            s = r.split_once("*/").map(|(_, r)| r).unwrap_or("");
        } else if s.starts_with("-- ") || s.starts_with("--\t") || s.starts_with("--\n") || s.starts_with('#') {
            s = s.split_once('\n').map(|(_, r)| r).unwrap_or("");
        } else {
            break;
        }
    }
    s.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase()
}

/// A transaction through the tunnel (the module's words say how it is kept).
pub struct Tx {
    conn: Conn,
    /// The steps so far, as the request's tokens.
    steps: Vec<u8>,
    count: usize,
    /// The first statement that could not be undone by ROLLBACK (`CREATE`...), if any.
    lasting: Option<String>,
    /// Statements sent by the reads so far, all told.
    replayed: usize,
}

impl Tx {
    pub fn new(conn: Conn) -> Tx {
        Tx { conn, steps: Vec::new(), count: 0, lasting: None, replayed: 0 }
    }

    fn step(&mut self, kind: &str, sql: &str, params: &[Option<&str>], expect: Option<&str>) {
        tok_s(&mut self.steps, kind);
        tok_s(&mut self.steps, sql);
        params_tok(&mut self.steps, params);
        tok(&mut self.steps, expect.map(str::as_bytes));
        self.count += 1;
    }

    /// A write, kept to be sent when the transaction ends: how many rows it changes is not known
    /// until then, so the result says 0.
    pub fn execute(&mut self, sql: &str, params: &[Option<&str>]) -> Result<(Result1, bool), String> {
        let w = first_word(sql);
        if self.lasting.is_none() && !matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "SELECT" | "WITH" | "VALUES" | "TABLE") {
            self.lasting = Some(w);
        }
        self.step("x", sql, params, None);
        Ok((Result1::default(), false))
    }

    /// A read inside the transaction: the writes so far run and undone around it.
    pub fn query(&mut self, sql: &str) -> Result<Vec<(Result1, bool)>, String> {
        if let Some(w) = &self.lasting {
            return Err(format!("Over the tunnel, a transaction cannot read after {w}: the read would run it for good. Read first, or end the transaction before it"));
        }
        self.replayed += self.count + 1;
        if self.replayed > MAX_REPLAYED {
            return Err(format!("Over the tunnel, this transaction mixes too many reads with its writes ({} statements sent again): read first, then write", self.replayed));
        }
        let mut args = Vec::new();
        tok_s(&mut args, "dry");
        tok_s(&mut args, &(self.count + 1).to_string());
        args.extend_from_slice(&self.steps);
        tok_s(&mut args, "q");
        tok_s(&mut args, sql);
        params_tok(&mut args, &[]);
        tok(&mut args, None);
        let a = self.conn.call("batch", &args)?;
        let digest = a.digest.ok_or("The tunnel's answer has no digest")?;
        self.step("q", sql, &[], Some(&digest));
        Ok(a.results)
    }

    /// Everything sent and kept, if every read still gives what it gave.
    pub fn commit(&mut self) -> Result<(), String> {
        if self.count == 0 {
            return Ok(());
        }
        let mut args = Vec::new();
        tok_s(&mut args, "commit");
        tok_s(&mut args, &self.count.to_string());
        args.extend_from_slice(&self.steps);
        self.conn.call("batch", &args)?;
        self.steps.clear();
        self.count = 0;
        Ok(())
    }

    /// Nothing sent: nothing to undo.
    pub fn rollback(&mut self) {
        self.steps.clear();
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_read_and_refused() {
        assert_eq!(parse_url("https://shop.example.com/phai-tunnel.php").unwrap(), Url { tls: true, host: "shop.example.com".into(), port: 443, path: "/phai-tunnel.php".into() });
        assert_eq!(parse_url(" HTTPS://shop.example.com:8443/a/b.php?x=1#top ").unwrap(), Url { tls: true, host: "shop.example.com".into(), port: 8443, path: "/a/b.php?x=1".into() });
        assert_eq!(parse_url("https://[2001:db8::1]/t.php").unwrap().host, "2001:db8::1");
        assert_eq!(parse_url("https://example.com").unwrap().path, "/");
        assert_eq!(parse_url("http://127.0.0.1:8080/t.php").unwrap().port, 8080);
        assert!(parse_url("http://localhost/t.php").is_ok());
        assert!(parse_url("http://example.com/t.php").unwrap_err().contains("https://"), "the password would cross in the open");
        assert!(parse_url("ftp://example.com/t.php").is_err());
        assert!(parse_url("example.com/t.php").is_err());
        assert!(parse_url("https://user:pw@example.com/t.php").is_err());
        assert!(parse_url("https://example.com:99999/t.php").is_err());
        assert!(parse_url("https:///t.php").is_err());
        assert!(parse_url("https://example.com/a b.php").is_err());
    }

    #[test]
    fn keys_made_and_checked() {
        let k = new_key();
        assert_eq!(k.len(), 64);
        assert_ne!(k, new_key());
        let php = php_file(&k).unwrap();
        assert!(php.contains(&format!("define('PHAI_TUNNEL_KEY', '{k}');")));
        assert!(!php.contains("{{KEY}}"));
        assert!(php_file("abc").is_err());
        assert!(php_file(&k.to_ascii_uppercase()).is_err(), "the file checks lower-case digits");
        assert!(php_file(&"g".repeat(64)).is_err());
    }

    #[test]
    fn first_words() {
        assert_eq!(first_word("  /* x */ -- y\n # z\n insert INTO t"), "INSERT");
        assert_eq!(first_word("update t"), "UPDATE");
        assert_eq!(first_word("CREATE TABLE t"), "CREATE");
        assert_eq!(first_word("/* never closed"), "");
    }

    /// An answer as the file seals it, for `nonce`.
    fn sealed(keys: &Keys, nonce: &[u8; 16], frames: &[u8]) -> Vec<u8> {
        let mut ct = frames.to_vec();
        keys.xor(b'r', nonce, &mut ct);
        let tag = hmac(&keys.mac, &[b"r", nonce, &ct]);
        let mut out = MARK.to_vec();
        out.extend_from_slice(&ct);
        out.extend_from_slice(&tag);
        out
    }

    fn conn() -> Conn {
        Conn::new(&Login { url: "http://127.0.0.1:1/t.php", key: &"ab".repeat(32), trust_cert: false, host: "localhost", port: 3306, user: "u", password: "p", database: None }).unwrap()
    }

    #[test]
    fn answers_unsealed_checked_and_read() {
        let c = conn();
        let nonce = [7u8; 16];
        let mut frames = Vec::new();
        frames.extend_from_slice(b"H6:8.0.27");
        frames.extend_from_slice(b"C1:22:id12:\xe0\xb8\x8a\xe0\xb8\xb7\xe0\xb9\x88\xe0\xb8\xad");
        frames.extend_from_slice(b"R1:1~");
        frames.extend_from_slice(b"R1:2d19:0.10000000000000001");
        frames.extend_from_slice(b"D1:1A1:3G3:abcZ");
        let body = sealed(&c.keys, &nonce, &frames);
        let a = c.open(&nonce, 200, &body, None).unwrap();
        assert_eq!(a.version, "8.0.27");
        assert_eq!(a.results.len(), 2);
        assert_eq!(a.results[0].0.columns, ["id", "ชื่อ"]);
        assert_eq!(a.results[0].0.rows, vec![vec![Some("1".into()), None], vec![Some("2".into()), Some("0.1".into())]]);
        assert!(a.results[0].1, "cut");
        assert_eq!(a.results[1].0.affected, 3);
        assert_eq!(a.digest.as_deref(), Some("abc"));
        // A notice the host printed before the file ran is passed over.
        let mut noisy = b"<b>Notice</b>: something\n".to_vec();
        noisy.extend_from_slice(&body);
        assert!(c.open(&nonce, 200, &noisy, None).is_ok());
        // One bit changed, the end cut off, another request's nonce: refused.
        let mut changed = body.clone();
        changed[MARK.len() + 3] ^= 1;
        assert!(c.open(&nonce, 200, &changed, None).unwrap_err().contains("cut off or changed"));
        assert!(c.open(&nonce, 200, &body[..body.len() - 5], None).unwrap_err().contains("cut off or changed"));
        assert!(c.open(&[8u8; 16], 200, &body, None).is_err());
        // Sealed but stopped before its end (no Z): cut off.
        let short = sealed(&c.keys, &nonce, b"H6:8.0.27C1:12:id");
        assert!(c.open(&nonce, 200, &short, None).unwrap_err().contains("cut off"));
        // The server's error, as the direct connection words it.
        let e = sealed(&c.keys, &nonce, b"E4:10645:2800026:Access denied for user 'u'");
        assert_eq!(c.open(&nonce, 200, &e, None).unwrap_err(), "(1064) Access denied for user 'u'");
        let e = sealed(&c.keys, &nonce, b"E1:05:PT0017:changed");
        assert!(c.open(&nonce, 200, &e, None).unwrap_err().starts_with(crate::SAVE_CONFLICT));
    }

    #[test]
    fn what_hosts_answer_instead() {
        let c = conn();
        let n = [1u8; 16];
        assert!(c.open(&n, 404, b"<h1>Not Found</h1>", None).unwrap_err().contains("404"));
        assert!(c.open(&n, 403, b"phai-tunnel: wrong key: this file was made by another copy", None).unwrap_err().contains("wrong key"));
        assert!(c.open(&n, 406, b"<html>Not Acceptable! mod_security</html>", None).unwrap_err().contains("firewall"));
        assert!(c.open(&n, 301, b"", Some("https://www.example.com/t.php".into())).unwrap_err().contains("https://www.example.com/t.php"));
        assert!(c.open(&n, 200, b"<html><body>Welcome</body></html>", None).unwrap_err().contains("Welcome"));
        assert!(c.open(&n, 200, b"", None).unwrap_err().contains("nothing"));
    }

    #[test]
    fn http_bodies() {
        let (s, b, _) = http_body(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA").unwrap();
        assert_eq!((s, b.as_slice()), (200, &b"hello"[..]));
        let (_, b, _) = http_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;x=y\r\n world\r\n0\r\n\r\n").unwrap();
        assert_eq!(b, b"hello world");
        let (_, b, _) = http_body(b"HTTP/1.0 200 OK\r\n\r\nto the end").unwrap();
        assert_eq!(b, b"to the end");
        assert!(http_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\nshort").is_err());
        assert!(http_body(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort").is_err());
        assert!(http_body(b"garbage").is_err());
        let (s, _, l) = http_body(b"HTTP/1.1 302 Found\r\nLocation: https://x/y\r\n\r\n").unwrap();
        assert_eq!((s, l.as_deref()), (302, Some("https://x/y")));
    }

    /// The PHP programs on this computer to try the file with: `PHAI_PHP`, or DesktopServer's.
    fn phps() -> Vec<std::path::PathBuf> {
        if let Some(p) = std::env::var_os("PHAI_PHP") {
            return vec![p.into()];
        }
        ["php56", "php74", "php82", "php84"].iter().map(|v| std::path::PathBuf::from(format!(r"D:\DesktopServer\{v}\php.exe"))).filter(|p| p.exists()).collect()
    }

    /// PHP's own web server, stopped when dropped.
    struct Web(std::process::Child);

    impl Drop for Web {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// The whole way: the file this module makes, run by each PHP here under its own web server,
    /// its mysqli logged in to a phai-sql-server; queries, prepared statements, NULL, Thai, a
    /// megabyte, a result cut at its rows, Binding's save and its conflicts, all or nothing, a
    /// wrong key and a wrong password.
    #[test]
    fn through_php_to_a_server() {
        let phps = phps();
        if phps.is_empty() {
            eprintln!("no php here: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("phai-data-tunnel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // PHAI_TUNNEL_MYSQL=port:user:password - a real MySQL on this computer instead.
        let (db_port, user, password) = match std::env::var("PHAI_TUNNEL_MYSQL") {
            Ok(v) => {
                let mut f = v.splitn(3, ':');
                (f.next().unwrap().parse().unwrap(), f.next().unwrap().to_string(), f.next().unwrap_or("").to_string())
            }
            Err(_) => {
                phai_sql::server::set_password(&dir, "admin", "ไผ่-pass-1").unwrap();
                let mut cfg = phai_sql::server::Config::new(&dir);
                cfg.addr = "127.0.0.1:0".parse().unwrap();
                let server = phai_sql::server::Server::bind(cfg).unwrap();
                let port = server.local_addr().unwrap().port();
                std::thread::spawn(move || server.run());
                (port, "admin".to_string(), "ไผ่-pass-1".to_string())
            }
        };
        for php in phps {
            let name = php.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "php".into());
            eprintln!("{name}");
            one_php(&php, &dir.join(format!("web-{name}")), (db_port, &user, &password), &name);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn one_php(php: &std::path::Path, web: &std::path::Path, (db_port, user, password): (u16, &str, &str), name: &str) {
        use crate::{Binding, Connection, Kind, SAVE_CONFLICT};
        std::fs::create_dir_all(web).unwrap();
        let key = new_key();
        std::fs::write(web.join(FILE_NAME), php_file(&key).unwrap()).unwrap();
        let port = free_port();
        let _web = Web(std::process::Command::new(php).arg("-S").arg(format!("127.0.0.1:{port}")).arg("-t").arg(web).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap());
        let start = std::time::Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(start.elapsed() < Duration::from_secs(15), "{name}'s web server did not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        let c = Connection { kind: Kind::MySql, host: "127.0.0.1".into(), port: db_port, user: user.into(), password: password.into(), tunnel: format!("http://127.0.0.1:{port}/{FILE_NAME}"), tunnel_key: key.clone(), ..Default::default() };
        match c.test() {
            Ok(v) => assert!(!v.is_empty()),
            // PHP 5.6's mysqli knows no caching_sha2_password, phai-sql-server's (and MySQL 8's
            // default): the server's refusal comes through the tunnel as it is.
            Err(e) if name == "php56" && e.starts_with("(2054)") => {
                eprintln!("{name}: {e}");
                return;
            }
            Err(e) => panic!("{name}: {e}"),
        }
        assert!(c.label().ends_with(" via 127.0.0.1"), "{}", c.label());
        let db = format!("phai_tunnel_{name}");
        let _ = c.query(None, &format!("DROP DATABASE IF EXISTS {db}"));
        c.create_database(&db).unwrap();
        let d = Some(db.as_str());
        c.query(d, "CREATE TABLE p (id INT PRIMARY KEY AUTO_INCREMENT, name VARCHAR(40), price DOUBLE, note MEDIUMTEXT)").unwrap();
        // Values apart from the SQL: Thai, a DOUBLE, NULL.
        assert_eq!(c.execute(d, "INSERT INTO p (name, price, note) VALUES (?, ?, ?)", &[Some("ปากกา".into()), Some("0.1".into()), None]).unwrap().affected, 1);
        let g = c.execute(d, "SELECT name, price, note FROM p WHERE id = ?", &[Some("1".into())]).unwrap();
        assert_eq!(g.columns, ["name", "price", "note"]);
        assert_eq!(g.rows, vec![vec!["ปากกา".to_string(), "0.1".into(), "NULL".into()]]);
        // Several statements as text: the last result shown.
        let g = c.query(d, "INSERT INTO p (name, price) VALUES ('สมุด', 25); INSERT INTO p (name, price) VALUES ('ยางลบ', 5); SELECT name FROM p ORDER BY id").unwrap();
        assert_eq!(g.rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["ปากกา", "สมุด", "ยางลบ"]);
        assert!(c.query(d, "SELEC 1").unwrap_err().starts_with('('), "the server's error, as a direct connection gives it");
        // A megabyte each way, past the file's 64 KB pieces.
        let big: String = "ไผ่ bamboo ".repeat(70_000);
        c.execute(d, "UPDATE p SET note = ? WHERE id = 2", &[Some(big.clone())]).unwrap();
        assert_eq!(c.query(d, "SELECT note FROM p WHERE id = 2").unwrap().rows[0][0], big);
        // A result cut at its rows.
        let values: Vec<String> = (0..1005).map(|i| format!("('n{i}', {i})")).collect();
        c.query(d, &format!("CREATE TABLE many (name VARCHAR(10), v INT); INSERT INTO many VALUES {}", values.join(","))).unwrap();
        let g = c.query(d, "SELECT * FROM many").unwrap();
        assert_eq!((g.rows.len(), g.cut), (crate::MAX_ROWS, true));
        assert_eq!(c.tables(&db).unwrap().len(), 2);
        // Binding's save: all of it in one transaction.
        let b = Binding::new(c.clone(), &db, "p", &["id", "name", "price"], &["id"]);
        let rows = b.load().unwrap();
        let mut edited: Vec<(usize, Vec<String>)> = rows.iter().cloned().enumerate().map(|(i, r)| (i + 1, r)).collect();
        edited[0].1[2] = "12.5".into();
        edited.remove(2);
        edited.push((0, vec![String::new(), "ไม้บรรทัด".into(), "8".into()]));
        assert_eq!(b.save(&edited).unwrap(), 3);
        assert_eq!(c.query(d, "SELECT name, price FROM p ORDER BY id").unwrap().rows, vec![vec!["ปากกา".to_string(), "12.5".into()], vec!["สมุด".into(), "25".into()], vec!["ไม้บรรทัด".into(), "8".into()]]);
        // Someone else's change after the rows were read: seen by the save's own read.
        let mine = b.load().unwrap();
        c.query(d, "UPDATE p SET price = 30 WHERE id = 2").unwrap();
        let mut edited: Vec<(usize, Vec<String>)> = mine.iter().cloned().enumerate().map(|(i, r)| (i + 1, r)).collect();
        edited[1].1[2] = "26".into();
        assert!(b.save(&edited).unwrap_err().starts_with(SAVE_CONFLICT));
        // ... and between the save's read and its end: seen when the reads run again.
        let other = c.clone();
        let db2 = db.clone();
        let e = c
            .transaction(&db, |tx| {
                tx.query("SELECT price FROM p WHERE id = 1")?;
                other.query(Some(&db2), "UPDATE p SET price = 99 WHERE id = 1")?;
                tx.execute("UPDATE p SET name = 'x' WHERE id = 1", &[])?;
                Ok(())
            })
            .unwrap_err();
        assert!(e.starts_with(SAVE_CONFLICT), "{e}");
        assert_eq!(c.query(d, "SELECT name FROM p WHERE id = 1").unwrap().rows[0][0], "ปากกา", "nothing kept");
        // A read sees the transaction's own writes; a failing write undoes all.
        let e = c
            .transaction(&db, |tx| {
                tx.execute("INSERT INTO p (id, name) VALUES (50, 'a')", &[])?;
                assert_eq!(tx.query("SELECT COUNT(*) FROM p WHERE id = 50")?, vec![vec!["1".to_string()]]);
                tx.execute("INSERT INTO p (id, name) VALUES (50, 'again')", &[])?;
                Ok(())
            })
            .unwrap_err();
        assert!(e.starts_with('('), "{e}");
        assert_eq!(c.query(d, "SELECT COUNT(*) FROM p WHERE id = 50").unwrap().rows[0][0], "0", "all or nothing");
        // A wrong key, a wrong password.
        let wrong = Connection { tunnel_key: new_key(), ..c.clone() };
        assert!(wrong.test().unwrap_err().contains("wrong key"), "{:?}", wrong.test());
        let wrong = Connection { password: "nope".into(), ..c.clone() };
        let e = wrong.test().unwrap_err();
        assert!(e.contains("1045") || e.contains("Access denied"), "{e}");
        // A browser's visit: only "ready".
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("GET /{FILE_NAME} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).unwrap();
        let mut page = String::new();
        let _ = s.read_to_string(&mut page);
        assert!(page.contains("Phai Tunnel 1: ready") && !page.contains("mysqli: missing"), "{page}");
        c.query(None, &format!("DROP DATABASE {db}")).unwrap();
    }

    #[test]
    fn a_transaction_refuses_reads_after_lasting_statements() {
        let mut tx = Tx::new(conn());
        tx.execute("INSERT INTO t VALUES (1)", &[]).unwrap();
        tx.execute("CREATE TABLE u (a INT)", &[]).unwrap();
        assert!(tx.query("SELECT * FROM t").unwrap_err().contains("CREATE"));
    }
}
