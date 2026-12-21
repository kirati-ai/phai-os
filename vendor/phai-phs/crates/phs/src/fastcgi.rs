//! FastCGI 1.0 (Open Market, 1996), the Responder role: how nginx and Apache hand requests to
//! php-fpm, so PHS sits behind them the same way (docs/blueprint.md 3.1, week 9). Written from the
//! specification: records of an 8-byte header, name-value pairs, the CGI/1.1 variables (RFC 3875)
//! that carry the request, and the answer as a CGI response on STDOUT.

use std::io::{self, BufRead, Read, Write};

pub const VERSION: u8 = 1;
pub const BEGIN_REQUEST: u8 = 1;
pub const ABORT_REQUEST: u8 = 2;
pub const END_REQUEST: u8 = 3;
pub const PARAMS: u8 = 4;
pub const STDIN: u8 = 5;
pub const STDOUT: u8 = 6;
pub const STDERR: u8 = 7;
pub const DATA: u8 = 8;
pub const GET_VALUES: u8 = 9;
pub const GET_VALUES_RESULT: u8 = 10;
pub const UNKNOWN_TYPE: u8 = 11;

pub const RESPONDER: u16 = 1;
pub const KEEP_CONN: u8 = 1;

pub const REQUEST_COMPLETE: u8 = 0;
pub const CANT_MPX_CONN: u8 = 1;
pub const OVERLOADED: u8 = 2;
pub const UNKNOWN_ROLE: u8 = 3;

/// The most a record's content holds (its length is 16 bits).
pub const MAX_CONTENT: usize = 65535;

/// One record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub kind: u8,
    pub id: u16,
    pub content: Vec<u8>,
}

/// Reads one record; `Ok(None)` when the connection ended between records.
pub fn read_record<R: Read>(r: &mut R) -> io::Result<Option<Record>> {
    let mut head = [0u8; 8];
    let mut got = 0;
    while got < 8 {
        let n = r.read(&mut head[got..])?;
        if n == 0 {
            return if got == 0 { Ok(None) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
        }
        got += n;
    }
    if head[0] != VERSION {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "FastCGI: not version 1"));
    }
    let len = u16::from_be_bytes([head[4], head[5]]) as usize;
    let pad = head[6] as usize;
    let mut content = vec![0u8; len];
    r.read_exact(&mut content)?;
    let mut skip = [0u8; 255];
    r.read_exact(&mut skip[..pad])?;
    Ok(Some(Record { kind: head[1], id: u16::from_be_bytes([head[2], head[3]]), content }))
}

/// Writes one record, padded to a multiple of 8 bytes as the specification recommends.
pub fn write_record<W: Write>(w: &mut W, kind: u8, id: u16, content: &[u8]) -> io::Result<()> {
    debug_assert!(content.len() <= MAX_CONTENT);
    let pad = (8 - content.len() % 8) % 8;
    let [i1, i0] = id.to_be_bytes();
    let [l1, l0] = (content.len() as u16).to_be_bytes();
    w.write_all(&[VERSION, kind, i1, i0, l1, l0, pad as u8, 0])?;
    w.write_all(content)?;
    w.write_all(&[0u8; 8][..pad])
}

/// A stream (STDOUT) of any length, in records of at most [`MAX_CONTENT`].
pub fn write_stream<W: Write>(w: &mut W, kind: u8, id: u16, bytes: &[u8]) -> io::Result<()> {
    for piece in bytes.chunks(MAX_CONTENT) {
        write_record(w, kind, id, piece)?;
    }
    Ok(())
}

fn read_len(b: &[u8], i: &mut usize) -> Option<usize> {
    let first = *b.get(*i)?;
    if first & 0x80 == 0 {
        *i += 1;
        Some(first as usize)
    } else {
        let v = b.get(*i..*i + 4)?;
        *i += 4;
        Some((u32::from_be_bytes([v[0] & 0x7f, v[1], v[2], v[3]])) as usize)
    }
}

/// Name-value pairs: each length one byte below 128, else four with the top bit set.
pub fn read_pairs(b: &[u8]) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let nl = read_len(b, &mut i)?;
        let vl = read_len(b, &mut i)?;
        let name = b.get(i..i.checked_add(nl)?)?;
        i += nl;
        let value = b.get(i..i.checked_add(vl)?)?;
        i += vl;
        out.push((String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(value).into_owned()));
    }
    Some(out)
}

pub fn write_pairs(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let len = |out: &mut Vec<u8>, n: usize| {
        if n < 128 {
            out.push(n as u8);
        } else {
            out.extend_from_slice(&((n as u32) | 0x8000_0000).to_be_bytes());
        }
    };
    for (n, v) in pairs {
        len(&mut out, n.len());
        len(&mut out, v.len());
        out.extend_from_slice(n.as_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    out
}

/// What a request came with, before it is answered.
#[derive(Debug)]
pub struct Incoming {
    pub id: u16,
    pub keep: bool,
    pub request: phai_http::Request,
    /// The visitor's address as the web server in front says it (REMOTE_ADDR).
    pub remote: Option<std::net::IpAddr>,
}

/// Why a request could not be read: answer this status to the web server (or nothing).
#[derive(Debug)]
pub enum Refused {
    /// The connection ended or broke.
    Gone(io::Error),
    /// The body was over the limit: 413 to this request.
    TooLarge(u16, bool),
    /// Not a request this server answers (another role): END_REQUEST with this status.
    Role(u16, u8),
}

/// Answers a management record (id 0): GET_VALUES, anything else UNKNOWN_TYPE.
fn manage<W: Write>(conn: &mut W, rec: &Record) -> io::Result<()> {
    if rec.kind != GET_VALUES {
        return write_record(conn, UNKNOWN_TYPE, 0, &[rec.kind, 0, 0, 0, 0, 0, 0, 0]);
    }
    let asked = read_pairs(&rec.content).unwrap_or_default();
    let mut answer: Vec<(&str, &str)> = Vec::new();
    for (n, _) in &asked {
        match n.as_str() {
            "FCGI_MAX_CONNS" => answer.push(("FCGI_MAX_CONNS", "1024")),
            "FCGI_MAX_REQS" => answer.push(("FCGI_MAX_REQS", "1024")),
            "FCGI_MPXS_CONNS" => answer.push(("FCGI_MPXS_CONNS", "0")),
            _ => {}
        }
    }
    write_record(conn, GET_VALUES_RESULT, 0, &write_pairs(&answer))?;
    conn.flush()
}

/// Reads one whole request: BEGIN_REQUEST, its PARAMS, its STDIN (at most `max_body`, in
/// memory). Management records (GET_VALUES) are answered on the way. One request at a time on a
/// connection (no multiplexing, as nginx and Apache send).
pub fn read_request<S: Read + Write>(conn: &mut S, max_body: usize, max_params: usize) -> Result<Option<Incoming>, Refused> {
    let Some(mut inc) = read_head(conn, max_params)? else { return Ok(None) };
    let mut body = Vec::new();
    let mut stdin = Stdin::new(conn, inc.id);
    let mut piece = [0u8; 8192];
    loop {
        let n = stdin.read(&mut piece).map_err(Refused::Gone)?;
        if n == 0 {
            break;
        }
        if body.len() + n > max_body {
            return Err(Refused::TooLarge(inc.id, inc.keep));
        }
        body.extend_from_slice(&piece[..n]);
    }
    inc.request.body = body;
    Ok(Some(inc))
}

/// Reads a request up to its body: BEGIN_REQUEST and its PARAMS, to the empty PARAMS record. The
/// body follows in STDIN records: [`Stdin`] reads it as it comes (`request.body` is empty).
pub fn read_head<S: Read + Write>(conn: &mut S, max_params: usize) -> Result<Option<Incoming>, Refused> {
    let mut id = None;
    let mut keep = false;
    let mut params = Vec::new();
    loop {
        let Some(rec) = read_record(conn).map_err(Refused::Gone)? else {
            return if id.is_none() { Ok(None) } else { Err(Refused::Gone(io::ErrorKind::UnexpectedEof.into())) };
        };
        match rec.kind {
            _ if rec.id == 0 => manage(conn, &rec).map_err(Refused::Gone)?,
            BEGIN_REQUEST => {
                if let Some(current) = id {
                    // a second request while one is being read: no multiplexing
                    if rec.id != current {
                        end_request(conn, rec.id, 0, CANT_MPX_CONN).map_err(Refused::Gone)?;
                        continue;
                    }
                }
                let role = u16::from_be_bytes([*rec.content.first().unwrap_or(&0), *rec.content.get(1).unwrap_or(&0)]);
                keep = rec.content.get(2).is_some_and(|f| f & KEEP_CONN != 0);
                if role != RESPONDER {
                    return Err(Refused::Role(rec.id, UNKNOWN_ROLE));
                }
                id = Some(rec.id);
            }
            ABORT_REQUEST if Some(rec.id) == id => return Err(Refused::Gone(io::ErrorKind::ConnectionAborted.into())),
            PARAMS if Some(rec.id) == id => {
                if rec.content.is_empty() {
                    let pairs = read_pairs(&params).ok_or_else(|| Refused::Gone(io::Error::new(io::ErrorKind::InvalidData, "FastCGI: bad PARAMS")))?;
                    let id = rec.id;
                    let remote = pairs.iter().find(|(k, _)| k == "REMOTE_ADDR").and_then(|(_, v)| v.trim().parse().ok());
                    return Ok(Some(Incoming { id, keep, request: to_request(&pairs, Vec::new()), remote }));
                }
                if params.len() + rec.content.len() > max_params {
                    return Err(Refused::TooLarge(rec.id, keep));
                }
                params.extend_from_slice(&rec.content);
            }
            STDIN if Some(rec.id) == id => return Err(Refused::Gone(io::Error::new(io::ErrorKind::InvalidData, "FastCGI: STDIN before PARAMS ended"))),
            _ => {} // DATA, or a record of another request id: dropped
        }
    }
}

/// A request's body as it comes, in its STDIN records, to the empty one. Management records on
/// the way are answered, another request's records dropped; ABORT_REQUEST, or the connection
/// ending first, is an error, never a short body taken as whole.
pub struct Stdin<'a, S: Read + Write> {
    conn: &'a mut S,
    id: u16,
    rec: Vec<u8>,
    at: usize,
    done: bool,
}

impl<'a, S: Read + Write> Stdin<'a, S> {
    pub fn new(conn: &'a mut S, id: u16) -> Self {
        Stdin { conn, id, rec: Vec::new(), at: 0, done: false }
    }

    /// The empty STDIN record came: the next request starts on the connection.
    pub fn done(&self) -> bool {
        self.done
    }
}

impl<S: Read + Write> Read for Stdin<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.at < self.rec.len() {
                let n = buf.len().min(self.rec.len() - self.at);
                buf[..n].copy_from_slice(&self.rec[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            if self.done {
                return Ok(0);
            }
            let rec = read_record(self.conn)?.ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            match rec.kind {
                _ if rec.id == 0 => manage(self.conn, &rec)?,
                STDIN if rec.id == self.id => {
                    self.done = rec.content.is_empty();
                    self.rec = rec.content;
                    self.at = 0;
                }
                ABORT_REQUEST if rec.id == self.id => return Err(io::ErrorKind::ConnectionAborted.into()),
                BEGIN_REQUEST if rec.id != self.id => end_request(self.conn, rec.id, 0, CANT_MPX_CONN)?,
                _ => {}
            }
        }
    }
}

/// The CGI variables (RFC 3875 4.1) as phai-http's request: `REQUEST_METHOD`, `REQUEST_URI`
/// (`DOCUMENT_URI` and `QUERY_STRING` if not given), and every `HTTP_*` as a header.
pub fn to_request(pairs: &[(String, String)], body: Vec<u8>) -> phai_http::Request {
    let get = |n: &str| pairs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    let method = get("REQUEST_METHOD").unwrap_or("GET").to_string();
    let query = get("QUERY_STRING").unwrap_or("").to_string();
    let target = get("REQUEST_URI").map(str::to_string).unwrap_or_else(|| {
        let path = get("DOCUMENT_URI").or(get("SCRIPT_NAME")).unwrap_or("/");
        if query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{query}")
        }
    });
    let path = target.split('?').next().unwrap_or("/").to_string();
    let mut headers = Vec::new();
    for (k, v) in pairs {
        if let Some(h) = k.strip_prefix("HTTP_") {
            headers.push((h.to_ascii_lowercase().replace('_', "-"), v.clone()));
        }
    }
    // HTTPS is what the web server in front says (its HTTPS param), never a header a visitor
    // sent (HTTP_X_FORWARDED_PROTO): that one is dropped
    headers.retain(|(n, _)| n != "x-forwarded-proto");
    if get("HTTPS").is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("off")) || get("REQUEST_SCHEME") == Some("https") {
        headers.retain(|(n, _)| n != "x-forwarded-proto");
        headers.push(("x-forwarded-proto".into(), "https".into()));
    }
    if let Some(t) = get("CONTENT_TYPE").filter(|t| !t.is_empty()) {
        headers.push(("content-type".into(), t.to_string()));
    }
    if let Some(l) = get("CONTENT_LENGTH").filter(|t| !t.is_empty()) {
        headers.push(("content-length".into(), l.to_string()));
    }
    let minor = if get("SERVER_PROTOCOL") == Some("HTTP/1.0") { 0 } else { 1 };
    phai_http::Request { method, target, path, query, minor, headers, body }
}

pub fn end_request<W: Write>(w: &mut W, id: u16, app_status: u32, protocol: u8) -> io::Result<()> {
    let s = app_status.to_be_bytes();
    write_record(w, END_REQUEST, id, &[s[0], s[1], s[2], s[3], protocol, 0, 0, 0])?;
    w.flush()
}

/// The answer as a CGI response on STDOUT (RFC 3875 6): `Status:`, the fields, a blank line, the
/// body; the web server in front frames it for HTTP.
pub struct FcgiWire<'a, W: Write> {
    w: &'a mut W,
    id: u16,
    head_only: bool,
    started: bool,
    buf: Vec<u8>,
    began: Option<std::time::Instant>,
    /// The site has PHS's signature on (crate::sign): true unless [`FcgiWire::signing`] says not.
    signs: bool,
}

impl<'a, W: Write> FcgiWire<'a, W> {
    pub fn new(w: &'a mut W, id: u16, head_only: bool) -> Self {
        FcgiWire { w, id, head_only, started: false, buf: Vec::new(), began: None, signs: true }
    }

    /// Whether the site's pages carry PHS's signature ([`crate::sign::Seal::on`]).
    pub fn signing(mut self, on: bool) -> Self {
        self.signs = on;
        self
    }

    /// The answer's head says how long it took from `began` (`Server-Timing`).
    pub fn timed(mut self, began: std::time::Instant) -> Self {
        self.began = Some(began);
        self
    }
}

impl<W: Write> crate::out::Wire for FcgiWire<'_, W> {
    fn head(&mut self, status: u16, fields: &[(String, String)], len: Option<u64>) -> io::Result<()> {
        self.started = true;
        let mut h = format!("Status: {status} {}\r\n", phai_http::reason(status));
        for (n, v) in crate::out::clean_fields(fields) {
            h.push_str(&format!("{n}: {v}\r\n"));
        }
        if let Some(n) = len {
            h.push_str(&format!("Content-Length: {n}\r\n"));
        }
        if let Some(t) = self.began {
            h.push_str(&format!("Server-Timing: {}\r\n", crate::out::server_timing(t.elapsed())));
            h.push_str(&format!("Timing-Allow-Origin: {}\r\n", crate::out::TIMING_ORIGIN));
        }
        h.push_str("\r\n");
        self.buf.extend_from_slice(h.as_bytes());
        Ok(())
    }

    fn body(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.head_only {
            self.buf.extend_from_slice(bytes);
        }
        if self.buf.len() >= MAX_CONTENT {
            write_stream(self.w, STDOUT, self.id, &self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            write_stream(self.w, STDOUT, self.id, &self.buf)?;
            self.buf.clear();
        }
        write_record(self.w, STDOUT, self.id, &[])?;
        end_request(self.w, self.id, 0, REQUEST_COMPLETE)
    }

    fn started(&self) -> bool {
        self.started
    }

    fn began(&self) -> Option<std::time::Instant> {
        self.began
    }

    fn signs(&self) -> bool {
        self.signs
    }
}

/// Reads a CGI response from STDOUT records, for tests and for the asking side: status, fields, body.
pub fn read_response<R: BufRead>(r: &mut R, id: u16) -> io::Result<(u16, Vec<(String, String)>, Vec<u8>)> {
    let mut out = Vec::new();
    loop {
        let rec = read_record(r)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        if rec.id != id {
            continue;
        }
        match rec.kind {
            STDOUT => out.extend_from_slice(&rec.content),
            END_REQUEST => break,
            _ => {}
        }
    }
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no blank line"))?;
    let head = String::from_utf8_lossy(&out[..split]).into_owned();
    let body = out[split + 4..].to_vec();
    let mut status = 200;
    let mut fields = Vec::new();
    for line in head.split("\r\n") {
        if let Some((n, v)) = line.split_once(':') {
            if n.eq_ignore_ascii_case("status") {
                status = v.trim().split(' ').next().and_then(|s| s.parse().ok()).unwrap_or(200);
            } else {
                fields.push((n.to_string(), v.trim().to_string()));
            }
        }
    }
    Ok((status, fields, body))
}

/// The records a web server sends for one request, for tests and for `phs` asking itself.
pub fn request_bytes(id: u16, keep: bool, params: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let [r1, r0] = RESPONDER.to_be_bytes();
    write_record(&mut out, BEGIN_REQUEST, id, &[r1, r0, if keep { KEEP_CONN } else { 0 }, 0, 0, 0, 0, 0]).unwrap();
    let p = write_pairs(params);
    for piece in p.chunks(MAX_CONTENT) {
        write_record(&mut out, PARAMS, id, piece).unwrap();
    }
    write_record(&mut out, PARAMS, id, &[]).unwrap();
    for piece in body.chunks(MAX_CONTENT) {
        write_record(&mut out, STDIN, id, piece).unwrap();
    }
    write_record(&mut out, STDIN, id, &[]).unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::Wire;

    #[test]
    fn https_only_from_the_web_server() {
        let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let r = to_request(&p(&[("REQUEST_METHOD", "GET"), ("HTTP_X_FORWARDED_PROTO", "https")]), Vec::new());
        assert!(!crate::secure::is_https(&r), "a visitor's header is dropped");
        let r = to_request(&p(&[("REQUEST_METHOD", "GET"), ("HTTPS", "on")]), Vec::new());
        assert!(crate::secure::is_https(&r));
        let r = to_request(&p(&[("REQUEST_METHOD", "GET"), ("HTTPS", "off"), ("HTTP_X_FORWARDED_PROTO", "https")]), Vec::new());
        assert!(!crate::secure::is_https(&r));
    }

    #[test]
    fn pairs_both_lengths() {
        let long = "x".repeat(300);
        let b = write_pairs(&[("A", "1"), ("LONG", &long), ("ไทย", "ไผ่")]);
        let p = read_pairs(&b).unwrap();
        assert_eq!(p[1].1.len(), 300);
        assert_eq!(p[2], ("ไทย".to_string(), "ไผ่".to_string()));
        // a length past the end is refused, not read beyond
        assert!(read_pairs(&[5, 1, b'a']).is_none());
        assert!(read_pairs(&[0x80, 0, 0, 0]).is_none());
        assert!(read_pairs(&[0xff, 0xff, 0xff, 0xff, 0]).is_none());
    }

    /// A connection made of bytes to read and a place for what is written.
    struct Pipe {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Pipe {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.input.read(b)
        }
    }
    impl Write for Pipe {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.output.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_request_as_nginx_sends_it() {
        let body = b"qty=2".to_vec();
        let bytes = request_bytes(
            1,
            true,
            &[
                ("REQUEST_METHOD", "POST"),
                ("REQUEST_URI", "/product/7?buy"),
                ("QUERY_STRING", "buy"),
                ("CONTENT_TYPE", "application/x-www-form-urlencoded"),
                ("CONTENT_LENGTH", "5"),
                ("HTTP_HOST", "shop.example"),
                ("HTTP_ACCEPT_LANGUAGE", "th"),
                ("SERVER_PROTOCOL", "HTTP/1.1"),
            ],
            &body,
        );
        let mut p = Pipe { input: std::io::Cursor::new(bytes), output: Vec::new() };
        let inc = read_request(&mut p, 1 << 20, 64 << 10).unwrap().unwrap();
        assert!(inc.keep);
        let r = inc.request;
        assert_eq!((r.method.as_str(), r.path.as_str(), r.query.as_str()), ("POST", "/product/7", "buy"));
        assert_eq!(r.header("host"), Some("shop.example"));
        assert_eq!(r.header("accept-language"), Some("th"));
        assert_eq!(r.form(), vec![("qty".to_string(), "2".to_string())]);
        // nothing more on the connection
        assert!(read_request(&mut p, 1 << 20, 64 << 10).unwrap().is_none());
    }

    #[test]
    fn limits_roles_and_management() {
        let big = vec![b'a'; 200_000];
        let bytes = request_bytes(3, false, &[("REQUEST_METHOD", "POST")], &big);
        let mut p = Pipe { input: std::io::Cursor::new(bytes), output: Vec::new() };
        assert!(matches!(read_request(&mut p, 100_000, 64 << 10), Err(Refused::TooLarge(3, false))));

        let mut bytes = Vec::new();
        write_record(&mut bytes, BEGIN_REQUEST, 1, &[0, 2, 0, 0, 0, 0, 0, 0]).unwrap(); // the Authorizer role
        let mut p = Pipe { input: std::io::Cursor::new(bytes), output: Vec::new() };
        assert!(matches!(read_request(&mut p, 1, 1), Err(Refused::Role(1, UNKNOWN_ROLE))));

        let mut bytes = Vec::new();
        write_record(&mut bytes, GET_VALUES, 0, &write_pairs(&[("FCGI_MPXS_CONNS", "")])).unwrap();
        let mut p = Pipe { input: std::io::Cursor::new(bytes), output: Vec::new() };
        assert!(read_request(&mut p, 1, 1).unwrap().is_none());
        let rec = read_record(&mut std::io::Cursor::new(p.output)).unwrap().unwrap();
        assert_eq!(rec.kind, GET_VALUES_RESULT);
        assert_eq!(read_pairs(&rec.content).unwrap(), vec![("FCGI_MPXS_CONNS".to_string(), "0".to_string())]);

        // cut off inside a record
        let mut bytes = request_bytes(1, false, &[("REQUEST_METHOD", "GET")], &[]);
        bytes.truncate(20);
        let mut p = Pipe { input: std::io::Cursor::new(bytes), output: Vec::new() };
        assert!(matches!(read_request(&mut p, 1 << 20, 1 << 16), Err(Refused::Gone(_))));
    }

    #[test]
    fn answers_go_out_as_cgi_on_stdout() {
        let mut out = Vec::new();
        {
            let mut w = FcgiWire::new(&mut out, 9, false);
            w.head(404, &[("Content-Type".into(), "text/html; charset=utf-8".into())], Some(3)).unwrap();
            w.body(b"abc").unwrap();
            w.body(&vec![b'x'; 70_000]).unwrap();
            w.end().unwrap();
        }
        let (status, fields, body) = read_response(&mut std::io::Cursor::new(out), 9).unwrap();
        assert_eq!(status, 404);
        assert_eq!(fields[0].1, "text/html; charset=utf-8");
        assert_eq!(body.len(), 70_003);
    }

    #[test]
    fn a_page_signed_or_not_as_the_site_says() {
        let page = |on: bool| {
            let mut bytes = Vec::new();
            {
                let mut w = FcgiWire::new(&mut bytes, 3, false).signing(on);
                let mut out = crate::Out::new(&mut w, 200, vec![("Content-Type".into(), "text/html; charset=utf-8".into())], false);
                out.text("<!doctype html><html lang=th><body><p>x</p>").unwrap();
                out.sign().unwrap();
                out.text("</body></html>").unwrap();
                out.finish().unwrap();
            }
            let (_, _, body) = read_response(&mut std::io::Cursor::new(bytes), 3).unwrap();
            String::from_utf8(body).unwrap()
        };
        assert_eq!(page(true).matches("class=\"phs-sign\"").count(), 1);
        assert_eq!(page(false), "<!doctype html><html lang=th><body><p>x</p></body></html>");
    }
}
