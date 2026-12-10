//! FastCGI, the web server's side (stage ว3: PHP for Phai ERP through PHP-FPM; docs/web.md), from
//! the FastCGI Specification 1.0 (Open Market, 1996): records (3.3), name-value pairs (3.4),
//! the Responder role's BEGIN_REQUEST, PARAMS, STDIN, STDOUT, STDERR and END_REQUEST (5, 6.2),
//! and the CGI response head the script writes on STDOUT (RFC 3875 6.2: Status, Location,
//! Content-Type and the other fields).

use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const BEGIN_REQUEST: u8 = 1;
pub const ABORT_REQUEST: u8 = 2;
pub const END_REQUEST: u8 = 3;
pub const PARAMS: u8 = 4;
pub const STDIN: u8 = 5;
pub const STDOUT: u8 = 6;
pub const STDERR: u8 = 7;
/// One request per connection: always id 1 (the connection is closed after it, FCGI_KEEP_CONN 0).
pub const ID: u16 = 1;
/// The most a record carries (contentLength is 16 bits).
pub const MAX: usize = 65535;

/// One record (3.3): version 1, its type, the request's id, the content, padded to 8 bytes.
/// Content over [`MAX`] is the caller's to split.
pub fn record(kind: u8, content: &[u8]) -> Vec<u8> {
    let len = content.len().min(MAX);
    let pad = (8 - len % 8) % 8;
    let mut r = Vec::with_capacity(8 + len + pad);
    r.extend_from_slice(&[1, kind, (ID >> 8) as u8, ID as u8, (len >> 8) as u8, len as u8, pad as u8, 0]);
    r.extend_from_slice(&content[..len]);
    r.resize(r.len() + pad, 0);
    r
}

/// BEGIN_REQUEST for the Responder role (5.1), the connection not kept.
pub fn begin() -> Vec<u8> {
    record(BEGIN_REQUEST, &[0, 1, 0, 0, 0, 0, 0, 0])
}

/// A stream (PARAMS, STDIN) of `bytes` as records of at most [`MAX`], without its empty end.
pub fn stream(kind: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for piece in bytes.chunks(MAX) {
        out.extend(record(kind, piece));
    }
    out
}

/// Name-value pairs (3.4): each length in one byte below 128, else four with the top bit set.
pub fn pairs(list: &[(String, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    let len = |out: &mut Vec<u8>, n: usize| {
        if n < 128 {
            out.push(n as u8);
        } else {
            out.extend_from_slice(&((n as u32) | 0x8000_0000).to_be_bytes());
        }
    };
    for (n, v) in list {
        len(&mut out, n.len());
        len(&mut out, v.len());
        out.extend_from_slice(n.as_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    out
}

/// Reads name-value pairs back (for the tests; a server's side).
pub fn read_pairs(mut b: &[u8]) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let len = |b: &mut &[u8]| -> Option<usize> {
        let first = *b.first()?;
        if first < 128 {
            *b = &b[1..];
            Some(first as usize)
        } else {
            let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) & 0x7fff_ffff;
            *b = &b[4..];
            Some(n as usize)
        }
    };
    while !b.is_empty() {
        let (nl, vl) = (len(&mut b)?, len(&mut b)?);
        let n = String::from_utf8(b.get(..nl)?.to_vec()).ok()?;
        let v = String::from_utf8(b.get(nl..nl + vl)?.to_vec()).ok()?;
        b = &b[nl + vl..];
        out.push((n, v));
    }
    Some(out)
}

/// The next record from the application: its type and content (padding read and dropped). A
/// record of another request id, or a version that is not 1, is an error.
pub fn read_record(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    if h[0] != 1 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "FastCGI: not version 1"));
    }
    if u16::from_be_bytes([h[2], h[3]]) != ID && h[1] != 11 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "FastCGI: another request's record"));
    }
    let len = u16::from_be_bytes([h[4], h[5]]) as usize;
    let mut body = vec![0u8; len + h[6] as usize];
    r.read_exact(&mut body)?;
    body.truncate(len);
    Ok((h[1], body))
}

/// END_REQUEST's body (5.5): the script's exit status and the protocol's (0 complete, 1 can't
/// multiplex, 2 overloaded, 3 unknown role).
pub fn end_of(body: &[u8]) -> (u32, u8) {
    let app = body.get(..4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes).unwrap_or(0);
    (app, body.get(4).copied().unwrap_or(0))
}

/// A CGI head read: the status, the fields, the bytes it took.
pub type Head = (u16, Vec<(String, String)>, usize);

/// The CGI response head (RFC 3875 6.2) at the start of STDOUT: its status, its fields, and how
/// many bytes it took. `None` until the blank line has come; `Some(Err(()))` for a head that
/// is not one (a line without a colon, a status that is not three digits).
pub fn cgi_head(b: &[u8]) -> Option<Result<Head, ()>> {
    // the end: a blank line, CRLF or LF alone (PHP writes CRLF; a script by hand may not)
    let crlf = b.windows(4).position(|w| w == b"\r\n\r\n").map(|p| (p, p + 4));
    let lf = b.windows(2).position(|w| w == b"\n\n").map(|p| (p, p + 2));
    let (end, used) = match (crlf, lf) {
        (Some(a), Some(c)) => {
            if a.0 <= c.0 {
                a
            } else {
                c
            }
        }
        (Some(a), None) => a,
        (None, Some(c)) => c,
        (None, None) => return None,
    };
    let Ok(text) = std::str::from_utf8(&b[..end]) else { return Some(Err(())) };
    let mut status = None;
    let mut fields = Vec::new();
    for line in text.split('\n').map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()) {
        let Some((n, v)) = line.split_once(':') else { return Some(Err(())) };
        let (n, v) = (n.trim(), v.trim());
        if n.is_empty() || !n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
            return Some(Err(()));
        }
        if n.eq_ignore_ascii_case("status") {
            let code = v.split_whitespace().next().unwrap_or("");
            match code.parse::<u16>() {
                Ok(c) if code.len() == 3 && (100..600).contains(&c) => status = Some(c),
                _ => return Some(Err(())),
            }
            continue;
        }
        fields.push((n.to_string(), v.to_string()));
    }
    // a Location of its own with no Status is a redirect (6.2.3, 6.2.4)
    let located = fields.iter().any(|(n, v)| n.eq_ignore_ascii_case("location") && v.contains("://"));
    Some(Ok((status.unwrap_or(if located { 302 } else { 200 }), fields, used)))
}

/// Fields of the script's answer not sent on: those of one connection (phai-web frames the body
/// itself), and X-Powered-By, which only tells an attacker PHP's version.
pub fn dropped_field(name: &str) -> bool {
    ["connection", "keep-alive", "transfer-encoding", "te", "trailer", "upgrade", "x-powered-by"].contains(&name.to_ascii_lowercase().as_str())
}

/// What a request to a PHP site is (stage ว3), from the folder and the site's own path (`rest`,
/// still with its `/`):
/// - a `.php` file that is there, with what follows it as PATH_INFO (`/index.php/a/b`);
/// - another file that is there, sent as it is;
/// - a folder: its `index.html`, else its `index.php`;
/// - anything else: the site's `/index.php` when it has one (the front controller of Phai ERP
///   and most PHP programs: every path that is no file goes to it), else not found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Php {
    Script { file: PathBuf, name: String, info: String },
    File(PathBuf),
    Slash,
    NotFound,
}

pub fn php_target(folder: &Path, rest: &str) -> Php {
    use crate::{find, Found};
    // a part that ends in .php, with more after it: the script and its PATH_INFO
    let mut at = 0;
    for part in rest.split('/').skip(1) {
        at += 1 + part.len();
        if part.to_ascii_lowercase().ends_with(".php") {
            let (name, info) = rest.split_at(at);
            if let Found::File(f) = find(folder, name) {
                return Php::Script { file: f, name: name.to_string(), info: info.to_string() };
            }
            break;
        }
    }
    match find(folder, rest) {
        Found::File(f) => return Php::File(f),
        Found::Slash => return Php::Slash,
        Found::NotFound => {}
    }
    if rest.ends_with('/') {
        let name = format!("{rest}index.php");
        if let Found::File(f) = find(folder, &name) {
            return Php::Script { file: f, name, info: String::new() };
        }
    }
    match find(folder, "/index.php") {
        Found::File(f) => Php::Script { file: f, name: "/index.php".into(), info: String::new() },
        _ => Php::NotFound,
    }
}

/// What PHP is told of one request (RFC 3875 4.1, and what PHP-FPM reads).
pub struct Call<'a> {
    pub method: &'a str,
    /// As the asker sent it, with its query.
    pub target: &'a str,
    pub query: &'a str,
    pub minor: u8,
    pub headers: &'a [(String, String)],
    /// The script's file, its address (the site's path before it) and PATH_INFO.
    pub file: &'a Path,
    pub name: &'a str,
    pub info: &'a str,
    pub root: &'a str,
    pub server: &'a str,
    pub peer: &'a str,
    pub peer_port: u16,
    pub https: bool,
    pub length: Option<u64>,
}

/// The PARAMS of a call. The asker's fields as HTTP_*, except: Content-Type and Content-Length
/// (given as CONTENT_*), Proxy (httpoxy: it would become HTTP_PROXY, which programs take as
/// their proxy), the X-Forwarded-*/Forwarded fields (only phai-web knows who asked), and any
/// name with `_` or other than letters, digits and `-` (two fields that differ only by `-` and
/// `_` would become the same HTTP_ name, one hiding the other).
pub fn params(c: &Call) -> Vec<(String, String)> {
    let s = |v: &str| v.to_string();
    let mut p: Vec<(String, String)> = vec![
        (s("GATEWAY_INTERFACE"), s("CGI/1.1")),
        (s("SERVER_SOFTWARE"), s("Phai Web")),
        (s("SERVER_PROTOCOL"), format!("HTTP/1.{}", c.minor)),
        (s("SERVER_NAME"), s(c.server)),
        (s("SERVER_PORT"), s(if c.https { "443" } else { "80" })),
        (s("REQUEST_SCHEME"), s(if c.https { "https" } else { "http" })),
        (s("REQUEST_METHOD"), s(c.method)),
        (s("REQUEST_URI"), s(c.target)),
        (s("QUERY_STRING"), s(c.query)),
        (s("SCRIPT_FILENAME"), c.file.to_string_lossy().into_owned()),
        (s("SCRIPT_NAME"), s(c.name)),
        (s("DOCUMENT_URI"), s(c.name)),
        (s("DOCUMENT_ROOT"), s(c.root)),
        (s("REMOTE_ADDR"), s(c.peer)),
        (s("REMOTE_PORT"), c.peer_port.to_string()),
        // php-cgi's force-redirect check: this came through a web server
        (s("REDIRECT_STATUS"), s("200")),
    ];
    if !c.info.is_empty() {
        p.push((s("PATH_INFO"), s(c.info)));
    }
    if c.https {
        p.push((s("HTTPS"), s("on")));
    }
    if let Some(n) = c.length {
        p.push((s("CONTENT_LENGTH"), n.to_string()));
    }
    for (n, v) in c.headers {
        let l = n.to_ascii_lowercase();
        if l == "content-type" {
            p.push((s("CONTENT_TYPE"), s(v)));
            continue;
        }
        let skip = ["content-length", "proxy", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-prefix", "forwarded"].contains(&l.as_str());
        if skip || l.is_empty() || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            continue;
        }
        let key = format!("HTTP_{}", l.to_ascii_uppercase().replace('-', "_"));
        // a field sent twice: joined, as RFC 9110 5.3 allows (Cookie with "; ")
        match p.iter_mut().find(|(k, _)| *k == key) {
            Some((_, old)) => {
                old.push_str(if l == "cookie" { "; " } else { ", " });
                old.push_str(v);
            }
            None => p.push((key, s(v))),
        }
    }
    p
}
