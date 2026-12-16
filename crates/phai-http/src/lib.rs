//! HTTP/1.1, written from RFC 9110 (semantics) and RFC 9112 (the message syntax), for Phai's admin
//! pages and, later, updates handed out on the LAN (docs/blueprint.md 2.2). No TLS: blueprint 2.2
//! puts that in front of it (Apache today, Phai's own TLS 1.3 later).
//!
//! The server side reads one request with hard limits ([`Limits`]) and answers with a
//! [`Response`]; every connection is closed after its answer (`Connection: close`, RFC 9112 9.6),
//! which keeps a small server simple and is always allowed. The asking side ([`read_response`],
//! [`get`]) is for tests and for Phai machines asking each other.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

use std::io::{self, BufRead, Read, Write};

pub mod date;
pub mod url;

/// How much a request may hold before it is refused.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The request line (RFC 9112 3: "at least 8000 octets" should be accepted).
    pub line: usize,
    /// All header field lines together.
    pub header_bytes: usize,
    /// How many header field lines.
    pub headers: usize,
    /// The body, after chunks are joined.
    pub body: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { line: 8192, header_bytes: 16 * 1024, headers: 64, body: 1 << 20 }
    }
}

/// Why a request could not be read. [`Error::status`] is the answer to send, when one can be sent.
#[derive(Debug)]
pub enum Error {
    /// The bytes break RFC 9112's grammar or its framing rules: 400.
    Bad(&'static str),
    /// The request line is over [`Limits::line`]: 414.
    UriTooLong,
    /// The header fields are over [`Limits`]: 431.
    HeadersTooLarge,
    /// The body is over [`Limits::body`]: 413.
    BodyTooLarge,
    /// A transfer coding other than chunked: 501 (RFC 9112 6.1).
    NotImplemented,
    /// A major version other than 1: 505.
    Version,
    /// Reading failed (a time limit, a reset) or the connection ended inside a message.
    Io(io::Error),
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Bad(_) => Some(400),
            Error::UriTooLong => Some(414),
            Error::HeadersTooLarge => Some(431),
            Error::BodyTooLarge => Some(413),
            Error::NotImplemented => Some(501),
            Error::Version => Some(505),
            Error::Io(_) => None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Bad(why) => write!(f, "bad request: {why}"),
            Error::UriTooLong => f.write_str("request line too long"),
            Error::HeadersTooLarge => f.write_str("header fields too large"),
            Error::BodyTooLarge => f.write_str("body too large"),
            Error::NotImplemented => f.write_str("transfer coding not implemented"),
            Error::Version => f.write_str("HTTP version not supported"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// One request, as read.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: String,
    /// The request target as sent (RFC 9112 3.2).
    pub target: String,
    /// The path of the target, still percent-encoded (`/phai/` for `http://x/phai/?a=1` too).
    pub path: String,
    /// What follows `?`, without it.
    pub query: String,
    /// The minor version: 1 for HTTP/1.1, 0 for HTTP/1.0.
    pub minor: u8,
    /// Field names in lower case, values with the surrounding whitespace removed, in order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The first field of that name (names are case-insensitive, RFC 9110 5.1).
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }

    /// A cookie's value (RFC 6265 4.2: `Cookie: a=b; c=d`).
    pub fn cookie(&self, name: &str) -> Option<String> {
        for (_, v) in self.headers.iter().filter(|(n, _)| n == "cookie") {
            for pair in v.split(';') {
                if let Some((k, val)) = pair.trim().split_once('=') {
                    if k == name {
                        return Some(val.trim_matches('"').to_string());
                    }
                }
            }
        }
        None
    }

    /// The query's `name=value` pairs, decoded (application/x-www-form-urlencoded).
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        url::form_pairs(self.query.as_bytes())
    }

    /// The body's pairs, when it is a form (`application/x-www-form-urlencoded`).
    pub fn form(&self) -> Vec<(String, String)> {
        let is_form = self.header("content-type").map(|t| t.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/x-www-form-urlencoded")).unwrap_or(false);
        if is_form {
            url::form_pairs(&self.body)
        } else {
            Vec::new()
        }
    }
}

/// tchar of RFC 9110 5.6.2.
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn is_token(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(|&b| is_tchar(b))
}

/// One line without its end: CRLF, or a lone LF (RFC 9112 2.2 allows a recipient to take it).
/// `Ok(None)` when the connection ended before any byte of the line. A bare CR inside the line is
/// an error (RFC 9112 2.2).
fn read_line<R: BufRead>(r: &mut R, limit: usize, too_long: fn() -> Error) -> Result<Option<Vec<u8>>, Error> {
    let mut line = Vec::new();
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(Error::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "the connection ended inside a line")));
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        if line.len() + take > limit + 2 {
            return Err(too_long());
        }
        line.extend_from_slice(&buf[..take]);
        r.consume(take);
        if done {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.contains(&b'\r') {
                return Err(Error::Bad("a bare CR"));
            }
            if line.len() > limit {
                return Err(too_long());
            }
            return Ok(Some(line));
        }
    }
}

/// Header field lines up to the empty line (RFC 9112 5).
fn read_fields<R: BufRead>(r: &mut R, limits: &Limits) -> Result<Vec<(String, String)>, Error> {
    let mut fields = Vec::new();
    let mut bytes = 0;
    loop {
        let line = read_line(r, limits.header_bytes, || Error::HeadersTooLarge)?.ok_or_else(|| Error::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "the connection ended in the header")))?;
        if line.is_empty() {
            return Ok(fields);
        }
        bytes += line.len() + 2;
        if bytes > limits.header_bytes || fields.len() >= limits.headers {
            return Err(Error::HeadersTooLarge);
        }
        if line[0] == b' ' || line[0] == b'\t' {
            // obs-fold: RFC 9112 5.2 lets a server reject it
            return Err(Error::Bad("a folded header line"));
        }
        let colon = line.iter().position(|&b| b == b':').ok_or(Error::Bad("a header line without a colon"))?;
        let (name, value) = (&line[..colon], &line[colon + 1..]);
        if !is_token(name) {
            // includes whitespace before the colon, which RFC 9112 5.1 says MUST get a 400
            return Err(Error::Bad("a header name that is not a token"));
        }
        let value = trim_ows(value);
        if value.iter().any(|&b| b == 0 || b == b'\n' || b == b'\r') {
            return Err(Error::Bad("a control character in a header value"));
        }
        let name = String::from_utf8_lossy(name).to_ascii_lowercase();
        let value = String::from_utf8_lossy(value).into_owned();
        fields.push((name, value));
    }
}

fn trim_ows(mut s: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = s {
        s = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = s {
        s = rest;
    }
    s
}

/// The request line's three parts (RFC 9112 3).
fn parse_request_line(line: &[u8]) -> Result<(String, String, u8), Error> {
    let mut parts = line.split(|&b| b == b' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(Error::Bad("the request line is not three parts"));
    };
    if !is_token(method) {
        return Err(Error::Bad("the method is not a token"));
    }
    if target.is_empty() || target.iter().any(|&b| b <= b' ' || b >= 0x7f) {
        return Err(Error::Bad("the target has a space or a control character"));
    }
    let minor = match version {
        [b'H', b'T', b'T', b'P', b'/', major, b'.', minor] if major.is_ascii_digit() && minor.is_ascii_digit() => {
            if *major != b'1' {
                return Err(Error::Version);
            }
            minor - b'0'
        }
        _ => return Err(Error::Bad("not an HTTP version")),
    };
    Ok((String::from_utf8_lossy(method).into_owned(), String::from_utf8_lossy(target).into_owned(), minor))
}

/// The path and query of a target in origin-form (`/a?b`) or absolute-form (`http://h/a?b`);
/// `*` for OPTIONS (RFC 9112 3.2).
fn split_target(method: &str, target: &str) -> Result<(String, String), Error> {
    let rest = if target.starts_with('/') {
        target
    } else if target == "*" && method == "OPTIONS" {
        return Ok(("*".into(), String::new()));
    } else if let Some(after) = target.strip_prefix("http://").or_else(|| target.strip_prefix("https://")) {
        match after.find('/') {
            Some(i) => &after[i..],
            None => "/",
        }
    } else {
        return Err(Error::Bad("a target that is not a path"));
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split('#').next().unwrap_or("");
    Ok((path.to_string(), query.to_string()))
}

/// How a message's body is framed (RFC 9112 6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// No body (a request with neither field; a response to HEAD, 1xx, 204, 304).
    None,
    /// `Content-Length` bytes.
    Length(u64),
    /// `Transfer-Encoding: chunked`.
    Chunked,
    /// A response with neither field: the body runs to the end of the connection.
    Close,
}

/// The framing of a message with these fields: chunked, Content-Length, or neither (`none` then).
/// The rules of RFC 9112 6.3: both fields, a coding other than chunked, Transfer-Encoding in
/// HTTP/1.0, Content-Lengths that differ or are not numbers are errors.
fn framing(headers: &[(String, String)], minor: u8, none: Framing) -> Result<Framing, Error> {
    let te: Vec<&str> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding")).map(|(_, v)| v.as_str()).collect();
    let cl: Vec<&str> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.as_str()).collect();
    if !te.is_empty() {
        if !cl.is_empty() {
            return Err(Error::Bad("both Transfer-Encoding and Content-Length"));
        }
        if minor == 0 {
            return Err(Error::Bad("Transfer-Encoding in HTTP/1.0"));
        }
        let codings: Vec<String> = te.iter().flat_map(|v| v.split(',')).map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()).collect();
        if codings != ["chunked"] {
            return Err(Error::NotImplemented);
        }
        return Ok(Framing::Chunked);
    }
    if cl.is_empty() {
        return Ok(none);
    }
    // Several equal values (or a list of them) count as one; different ones are an error (6.3).
    let mut n: Option<u64> = None;
    for v in cl.iter().flat_map(|v| v.split(',')) {
        let v = v.trim();
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) || v.len() > 15 {
            return Err(Error::Bad("a Content-Length that is not a number"));
        }
        let x: u64 = v.parse().map_err(|_| Error::Bad("a Content-Length that is not a number"))?;
        if n.is_some_and(|m| m != x) {
            return Err(Error::Bad("two different Content-Lengths"));
        }
        n = Some(x);
    }
    Ok(Framing::Length(n.unwrap_or(0)))
}

/// How a request's body is framed (read it with [`Chunked`] or `take`, or [`read_request_body`]).
pub fn request_framing(req: &Request) -> Result<Framing, Error> {
    framing(&req.headers, req.minor, Framing::None)
}

/// How a response's body is framed; `head`: it answers a HEAD (no body whatever it says).
pub fn response_framing(res: &Response, head: bool) -> Result<Framing, Error> {
    if head || res.status == 204 || res.status == 304 || (100..200).contains(&res.status) {
        return Ok(Framing::None);
    }
    framing(&res.headers, 1, Framing::Close)
}

/// The body as RFC 9112 6.3 frames it: chunked, Content-Length, or none.
fn read_body<R: BufRead>(r: &mut R, headers: &[(String, String)], minor: u8, limits: &Limits) -> Result<Vec<u8>, Error> {
    match framing(headers, minor, Framing::None)? {
        Framing::Chunked => read_chunked(r, limits.body, limits),
        Framing::Length(n) => {
            if n > limits.body as u64 {
                return Err(Error::BodyTooLarge);
            }
            let mut body = vec![0; n as usize];
            r.read_exact(&mut body)?;
            Ok(body)
        }
        Framing::None | Framing::Close => Ok(Vec::new()),
    }
}

/// A chunked body (RFC 9112 7.1) read as plain bytes, a chunk at a time and never all in memory:
/// sizes in hexadecimal, extensions ignored, the trailer read and dropped. A size line or trailer
/// that breaks the grammar, or a connection that ends inside the body, is an error (never a short
/// body taken as whole).
pub struct Chunked<'a, R: BufRead> {
    r: &'a mut R,
    /// Bytes left of the chunk being read; `None` before a size line.
    left: Option<u64>,
    done: bool,
}

impl<'a, R: BufRead> Chunked<'a, R> {
    pub fn new(r: &'a mut R) -> Self {
        Chunked { r, left: None, done: false }
    }
}

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn as_io(e: Error) -> io::Error {
    match e {
        Error::Io(e) => e,
        e => io::Error::new(io::ErrorKind::InvalidData, e.to_string()),
    }
}

impl<R: BufRead> Read for Chunked<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left.is_none() {
            let line = read_line(self.r, 1024, || Error::Bad("a chunk size line too long")).map_err(as_io)?.ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            let size_text = trim_ows(line.split(|&b| b == b';').next().unwrap_or(&[]));
            if size_text.is_empty() || size_text.len() > 15 || !size_text.iter().all(u8::is_ascii_hexdigit) {
                return Err(bad("a chunk size that is not hexadecimal"));
            }
            let size = u64::from_str_radix(std::str::from_utf8(size_text).unwrap_or("0"), 16).map_err(|_| bad("a chunk size that is not hexadecimal"))?;
            if size == 0 {
                read_fields(self.r, &Limits::default()).map_err(as_io)?;
                self.done = true;
                return Ok(0);
            }
            self.left = Some(size);
        }
        let left = self.left.unwrap_or(0);
        let want = buf.len().min(left.min(usize::MAX as u64) as usize);
        let n = self.r.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        if left - n as u64 == 0 {
            // the chunk's CRLF (a lone LF taken too, as for lines)
            let mut end = [0u8; 1];
            self.r.read_exact(&mut end)?;
            if end[0] == b'\r' {
                self.r.read_exact(&mut end)?;
            }
            if end[0] != b'\n' {
                return Err(bad("a chunk longer than its size"));
            }
            self.left = None;
        } else {
            self.left = Some(left - n as u64);
        }
        Ok(n)
    }
}

/// Bytes written as a chunked body: each `write` one chunk, [`ChunkedWriter::finish`] the last
/// (empty) chunk. For a body whose length is not known when its head is sent.
pub struct ChunkedWriter<'a, W: Write> {
    w: &'a mut W,
}

impl<'a, W: Write> ChunkedWriter<'a, W> {
    pub fn new(w: &'a mut W) -> Self {
        ChunkedWriter { w }
    }

    pub fn finish(self) -> io::Result<()> {
        self.w.write_all(b"0\r\n\r\n")?;
        self.w.flush()
    }
}

impl<W: Write> Write for ChunkedWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut out = format!("{:x}\r\n", buf.len()).into_bytes();
        out.extend_from_slice(buf);
        out.extend_from_slice(b"\r\n");
        self.w.write_all(&out)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// chunked (RFC 9112 7.1): sizes in hexadecimal, extensions ignored, trailer fields read and dropped.
fn read_chunked<R: BufRead>(r: &mut R, max: usize, limits: &Limits) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    loop {
        let line = read_line(r, 1024, || Error::Bad("a chunk size line too long"))?.ok_or_else(|| Error::Io(io::ErrorKind::UnexpectedEof.into()))?;
        let size_text = line.split(|&b| b == b';').next().unwrap_or(&[]);
        let size_text = trim_ows(size_text);
        if size_text.is_empty() || size_text.len() > 8 || !size_text.iter().all(u8::is_ascii_hexdigit) {
            return Err(Error::Bad("a chunk size that is not hexadecimal"));
        }
        let size = usize::from_str_radix(std::str::from_utf8(size_text).unwrap_or("0"), 16).map_err(|_| Error::Bad("a chunk size that is not hexadecimal"))?;
        if size == 0 {
            read_fields(r, limits)?;
            return Ok(body);
        }
        if body.len() + size > max {
            return Err(Error::BodyTooLarge);
        }
        let start = body.len();
        body.resize(start + size, 0);
        r.read_exact(&mut body[start..])?;
        let mut end = [0u8; 2];
        r.read_exact(&mut end[..1])?;
        if end[0] == b'\r' {
            r.read_exact(&mut end[1..])?;
            if end[1] != b'\n' {
                return Err(Error::Bad("a chunk not ended by CRLF"));
            }
        } else if end[0] != b'\n' {
            return Err(Error::Bad("a chunk longer than its size"));
        }
    }
}

/// Reads one request. `Ok(None)`: the connection closed before a request began.
pub fn read_request<R: BufRead>(r: &mut R, limits: &Limits) -> Result<Option<Request>, Error> {
    let Some(mut req) = read_request_head(r, limits)? else { return Ok(None) };
    req.body = read_body(r, &req.headers, req.minor, limits)?;
    Ok(Some(req))
}

/// A request's body after [`read_request_head`], all of it (at most `limits.body`).
pub fn read_request_body<R: BufRead>(r: &mut R, req: &mut Request, limits: &Limits) -> Result<(), Error> {
    req.body = read_body(r, &req.headers, req.minor, limits)?;
    Ok(())
}

/// Reads a request's line and fields, and checks its framing, but not its body: for a body passed
/// on a piece at a time ([`request_framing`]). `body` is empty.
pub fn read_request_head<R: BufRead>(r: &mut R, limits: &Limits) -> Result<Option<Request>, Error> {
    // RFC 9112 2.2: at least one empty line before the request line is ignored.
    let mut line = None;
    for _ in 0..4 {
        match read_line(r, limits.line, || Error::UriTooLong)? {
            None => return Ok(None),
            Some(l) if l.is_empty() => continue,
            Some(l) => {
                line = Some(l);
                break;
            }
        }
    }
    let line = line.ok_or(Error::Bad("empty lines and no request"))?;
    let (method, target, minor) = parse_request_line(&line)?;
    let headers = read_fields(r, limits)?;
    // RFC 9112 3.2: a 1.1 request has exactly one Host; more than one is always an error.
    let hosts = headers.iter().filter(|(n, _)| n == "host").count();
    if hosts > 1 || (minor >= 1 && hosts == 0) {
        return Err(Error::Bad("not exactly one Host"));
    }
    let (path, query) = split_target(&method, &target)?;
    framing(&headers, minor, Framing::None)?;
    Ok(Some(Request { method, target, path, query, minor, headers, body: Vec::new() }))
}

/// The reason phrase for a status code (RFC 9110 15).
pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        414 => "URI Too Long",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        508 => "Loop Detected",
        _ => "",
    }
}

/// An answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Vec::new() }
    }

    /// A page: UTF-8 HTML.
    pub fn html(status: u16, body: impl Into<String>) -> Response {
        Response::new(status).with("Content-Type", "text/html; charset=utf-8").body(body.into().into_bytes())
    }

    /// A short plain answer, for errors that come before any page.
    pub fn text(status: u16, body: &str) -> Response {
        Response::new(status).with("Content-Type", "text/plain; charset=utf-8").body(body.as_bytes().to_vec())
    }

    /// 303 See Other to `location` (after a form is sent, RFC 9110 15.4.4).
    pub fn see_other(location: &str) -> Response {
        Response::new(303).with("Location", location)
    }

    pub fn with(mut self, name: &str, value: &str) -> Response {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn body(mut self, body: Vec<u8>) -> Response {
        self.body = body;
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The bytes on the wire: status line, Date, Server, Content-Length, Connection: close, the
    /// response's own fields, then the body (none for HEAD, 204 and 304, RFC 9110 9.3.2, 6.4.1).
    /// A `Server` field among the response's own replaces the default (`phaid`).
    pub fn to_bytes(&self, now_unix: u64, head: bool) -> Vec<u8> {
        let no_body = self.status == 204 || self.status == 304 || (100..200).contains(&self.status);
        let mut out = self.head_bytes(now_unix, self.body.len() as u64);
        if !head && !no_body {
            out.extend_from_slice(&self.body);
        }
        out
    }

    /// The status line and fields only, with `Content-Length: length` (none for 1xx, 204 and
    /// 304): for a body sent after them a piece at a time (a large file).
    pub fn head_bytes(&self, now_unix: u64, length: u64) -> Vec<u8> {
        self.head_framed(now_unix, Framing::Length(length))
    }

    /// The status line and fields, the body framed as said: `Length` (Content-Length), `Chunked`
    /// (Transfer-Encoding: chunked, for an HTTP/1.1 asker), `Close` (neither: the body ends when the
    /// connection does), `None` (no body field). Always `Connection: close`, except a 101 (the
    /// connection goes on as the other protocol).
    pub fn head_framed(&self, now_unix: u64, body: Framing) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status)).into_bytes();
        let no_body = self.status == 204 || self.status == 304 || (100..200).contains(&self.status);
        let mut fields = vec![("Date".to_string(), date::imf_fixdate(now_unix))];
        if self.header("Server").is_none() {
            fields.push(("Server".to_string(), "phaid".to_string()));
        }
        if !no_body {
            match body {
                Framing::Length(n) => fields.push(("Content-Length".to_string(), n.to_string())),
                Framing::Chunked => fields.push(("Transfer-Encoding".to_string(), "chunked".to_string())),
                Framing::Close | Framing::None => {}
            }
        }
        if self.status != 101 {
            fields.push(("Connection".to_string(), "close".to_string()));
        }
        for (n, v) in fields.iter().chain(self.headers.iter()) {
            // a value never carries a line break into the message
            let v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
            out.extend_from_slice(format!("{n}: {v}\r\n").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out
    }

    pub fn write_to<W: Write>(&self, w: &mut W, now_unix: u64, head: bool) -> io::Result<()> {
        w.write_all(&self.to_bytes(now_unix, head))?;
        w.flush()
    }
}

/// The answer to a request that could not be read, if one can be sent.
pub fn error_response(e: &Error) -> Option<Response> {
    e.status().map(|s| Response::text(s, &format!("{s} {}\n", reason(s))))
}

/// A response's status line and fields, its body left to read ([`response_framing`]).
pub fn read_response_head<R: BufRead>(r: &mut R) -> Result<Response, Error> {
    let limits = Limits { line: 8192, header_bytes: 64 * 1024, headers: 200, body: 0 };
    let line = read_line(r, limits.line, || Error::UriTooLong)?.ok_or_else(|| Error::Io(io::ErrorKind::UnexpectedEof.into()))?;
    let text = String::from_utf8_lossy(&line);
    let mut parts = text.splitn(3, ' ');
    let (Some(version), Some(code)) = (parts.next(), parts.next()) else { return Err(Error::Bad("not a status line")) };
    if !version.starts_with("HTTP/1.") {
        return Err(Error::Version);
    }
    let status: u16 = match code.parse() {
        Ok(s) if code.len() == 3 && (100..600).contains(&s) => s,
        _ => return Err(Error::Bad("a status code that is not three digits")),
    };
    let headers = read_fields(r, &limits)?;
    Ok(Response { status, headers, body: Vec::new() })
}

/// A response as the asking side reads it (RFC 9112 4, 6.3).
pub fn read_response<R: BufRead>(r: &mut R, head: bool) -> Result<Response, Error> {
    read_response_upto(r, head, 256 << 20)
}

/// [`read_response`] with a body of at most `most` bytes ([`Error::BodyTooLarge`] past it, never
/// held whole first): a server that answers for another takes no more than it will pass on.
pub fn read_response_upto<R: BufRead>(r: &mut R, head: bool, most: usize) -> Result<Response, Error> {
    let limits = Limits { line: 8192, header_bytes: 64 * 1024, headers: 200, body: most };
    let line = read_line(r, limits.line, || Error::UriTooLong)?.ok_or_else(|| Error::Io(io::ErrorKind::UnexpectedEof.into()))?;
    let text = String::from_utf8_lossy(&line);
    let mut parts = text.splitn(3, ' ');
    let (Some(version), Some(code)) = (parts.next(), parts.next()) else { return Err(Error::Bad("not a status line")) };
    if !version.starts_with("HTTP/1.") {
        return Err(Error::Version);
    }
    let status: u16 = match code.parse() {
        Ok(s) if code.len() == 3 => s,
        _ => return Err(Error::Bad("a status code that is not three digits")),
    };
    let headers = read_fields(r, &limits)?;
    let mut res = Response { status, headers, body: Vec::new() };
    if head || status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(res);
    }
    if res.header("transfer-encoding").is_some() || res.header("content-length").is_some() {
        res.body = read_body(r, &res.headers, 1, &limits)?;
    } else {
        // no framing: the body runs to the end of the connection
        r.take(limits.body as u64 + 1).read_to_end(&mut res.body)?;
        if res.body.len() > limits.body {
            return Err(Error::BodyTooLarge);
        }
    }
    Ok(res)
}

/// Asks `addr` (`host:port`) for `path` with GET and reads the whole answer (10 s time limit).
pub fn get(addr: &str, path: &str) -> Result<Response, Error> {
    send(addr, "GET", path, &[], &[])
}

/// Where `addr` (`HOST:PORT`, `IPv4:PORT`, `[IPv6]:PORT` or `[IPv6%ZONE]:PORT`) is, and the Host header
/// to send there. A zone (RFC 4007 11: an interface's name, `eth1`, or its index, `3`) says which link a
/// link-local address is on; it becomes the address's scope id, and is never sent in the Host header
/// (RFC 6874 4). `index_of` gives an interface's index by its name. A zone that names no interface, or
/// is no interface name at all (`../x`, longer than 15 bytes), is refused.
pub fn target(addr: &str, index_of: &dyn Fn(&str) -> Option<u32>) -> io::Result<(std::net::SocketAddr, String)> {
    use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6, ToSocketAddrs};
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{addr}: {why}"));
    if let Some((inside, port)) = addr.strip_prefix('[').and_then(|r| r.split_once("]:")) {
        if let Some((ip, zone)) = inside.split_once('%') {
            let ip: Ipv6Addr = ip.parse().map_err(|_| bad("not an IPv6 address"))?;
            let port: u16 = port.parse().map_err(|_| bad("not a port"))?;
            let scope = match zone.parse::<u32>() {
                Ok(n) => n,
                Err(_) if interface_name(zone) => index_of(zone).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{addr}: no interface {zone}")))?,
                Err(_) => return Err(bad("not an interface name")),
            };
            return Ok((SocketAddr::V6(SocketAddrV6::new(ip, port, 0, scope)), format!("[{ip}]:{port}")));
        }
    }
    let to = addr.to_socket_addrs()?.next().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address"))?;
    Ok((to, addr.to_string()))
}

/// A Linux interface name: 1 to 15 bytes of letters, digits, `.`, `-`, `_` (never `/` or `..`).
fn interface_name(z: &str) -> bool {
    (1..=15).contains(&z.len()) && z != "." && z != ".." && z.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
}

/// An interface's index by its name, from /sys/class/net (Linux; elsewhere none).
fn interface_index(name: &str) -> Option<u32> {
    if !interface_name(name) {
        return None;
    }
    std::fs::read_to_string(format!("/sys/class/net/{name}/ifindex")).ok()?.trim().parse().ok()
}

/// Sends one request with `headers` and `body` (Content-Length added) and reads the answer.
pub fn send(addr: &str, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Response, Error> {
    let (to, host) = target(addr, &interface_index)?;
    let mut s = std::net::TcpStream::connect_timeout(&to, std::time::Duration::from_secs(10))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (n, v) in headers {
        req += &format!("{n}: {v}\r\n");
    }
    if !body.is_empty() || method == "POST" {
        req += &format!("Content-Length: {}\r\n", body.len());
    }
    req += "\r\n";
    s.write_all(req.as_bytes())?;
    s.write_all(body)?;
    read_response(&mut io::BufReader::new(s), method == "HEAD")
}

/// Sends one request whose body is `head` then `length - head.len()` bytes read from `rest`, a
/// piece at a time (a print job of hundreds of megabytes never sits in memory), and reads the
/// answer. `rest` ending early is an error, never a short body sent as whole. `wait`: how long the
/// answer may take once the body is sent (a printer may answer a big job only after taking it).
pub fn send_from(addr: &str, path: &str, headers: &[(&str, &str)], head: &[u8], rest: &mut dyn Read, length: u64, wait: std::time::Duration) -> Result<Response, Error> {
    let (to, host) = target(addr, &interface_index)?;
    let mut s = std::net::TcpStream::connect_timeout(&to, std::time::Duration::from_secs(10))?;
    s.set_write_timeout(Some(std::time::Duration::from_secs(60)))?;
    let mut req = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (n, v) in headers {
        req += &format!("{n}: {v}\r\n");
    }
    req += &format!("Content-Length: {length}\r\n\r\n");
    s.write_all(req.as_bytes())?;
    s.write_all(head)?;
    let mut left = length.saturating_sub(head.len() as u64);
    let mut buf = vec![0u8; 64 * 1024];
    while left > 0 {
        let want = buf.len().min(left.min(usize::MAX as u64) as usize);
        let n = rest.read(&mut buf[..want])?;
        if n == 0 {
            return Err(Error::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "the body ended before its length")));
        }
        s.write_all(&buf[..n])?;
        left -= n as u64;
    }
    s.set_read_timeout(Some(wait))?;
    read_response(&mut io::BufReader::new(s), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(bytes: &[u8]) -> Result<Option<Request>, Error> {
        read_request(&mut io::BufReader::new(bytes), &Limits::default())
    }

    fn status_of(bytes: &[u8]) -> Option<u16> {
        req(bytes).err().and_then(|e| e.status())
    }

    /// A reader that hands out one byte at a time, as a slow network would.
    struct Drip<'a>(&'a [u8]);
    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() || buf.is_empty() {
                return Ok(0);
            }
            buf[0] = self.0[0];
            self.0 = &self.0[1..];
            Ok(1)
        }
    }

    #[test]
    fn a_plain_get() {
        let r = req(b"GET /phai/status?x=1&y=%E0%B9%84%E0%B8%9C%E0%B9%88 HTTP/1.1\r\nHost: phai.local\r\nUser-Agent:  phone \r\nCookie: a=1; phai=abc\r\n\r\n").unwrap().unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.path, "/phai/status");
        assert_eq!(r.minor, 1);
        assert_eq!(r.header("HOST"), Some("phai.local"));
        assert_eq!(r.header("user-agent"), Some("phone"), "OWS around the value is not part of it");
        assert_eq!(r.cookie("phai").as_deref(), Some("abc"));
        assert_eq!(r.query_pairs(), vec![("x".into(), "1".into()), ("y".into(), "ไผ่".into())]);
        assert!(r.body.is_empty());
    }

    #[test]
    fn the_same_request_one_byte_at_a_time() {
        let bytes = b"POST /phai/login HTTP/1.1\r\nHost: h\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 14\r\n\r\npin=123456&x=+";
        let r = read_request(&mut io::BufReader::with_capacity(1, Drip(bytes)), &Limits::default()).unwrap().unwrap();
        assert_eq!(r.form(), vec![("pin".into(), "123456".into()), ("x".into(), " ".into())]);
    }

    #[test]
    fn lf_alone_and_leading_empty_lines() {
        let r = req(b"\r\n\nGET / HTTP/1.0\nHost: h\n\n").unwrap().unwrap();
        assert_eq!((r.path.as_str(), r.minor), ("/", 0));
        let r = req(b"GET / HTTP/1.0\r\n\r\n").unwrap().unwrap();
        assert!(r.header("host").is_none(), "HTTP/1.0 may leave out Host");
        assert!(req(b"").unwrap().is_none(), "closed before a request: not an error");
    }

    #[test]
    fn absolute_form_and_asterisk() {
        let r = req(b"GET http://phai.local/phai/?a=b#frag HTTP/1.1\r\nHost: phai.local\r\n\r\n").unwrap().unwrap();
        assert_eq!((r.path.as_str(), r.query.as_str()), ("/phai/", "a=b#frag"));
        assert_eq!(req(b"OPTIONS * HTTP/1.1\r\nHost: h\r\n\r\n").unwrap().unwrap().path, "*");
        assert_eq!(status_of(b"GET * HTTP/1.1\r\nHost: h\r\n\r\n"), Some(400));
        assert_eq!(status_of(b"GET phai HTTP/1.1\r\nHost: h\r\n\r\n"), Some(400));
    }

    #[test]
    fn grammar_errors_are_400() {
        for bad in [
            &b"GET /  HTTP/1.1\r\nHost: h\r\n\r\n"[..],               // two spaces
            b"GET / HTTP/1.1 x\r\nHost: h\r\n\r\n",                     // four parts
            b"G(T / HTTP/1.1\r\nHost: h\r\n\r\n",                       // method not a token
            b"GET / HTTPS/1.1\r\nHost: h\r\n\r\n",                      // not HTTP
            b"GET / HTTP/1.1\r\nHost : h\r\n\r\n",                      // space before the colon (9112 5.1)
            b"GET / HTTP/1.1\r\nHost: h\r\n folded\r\n\r\n",            // obs-fold
            b"GET / HTTP/1.1\r\nHost: h\r\nNoColon\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: a\rb\r\n\r\n",                    // bare CR
            b"GET / HTTP/1.1\r\n\r\n",                                  // 1.1 without Host
            b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",            // two Hosts
            b"GET /a\x01 HTTP/1.1\r\nHost: h\r\n\r\n",                  // control in target
        ] {
            assert_eq!(status_of(bad), Some(400), "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(status_of(b"GET / HTTP/2.0\r\nHost: h\r\n\r\n"), Some(505));
    }

    #[test]
    fn framing_is_never_guessed() {
        // RFC 9112 6.3: both framings, or two different lengths, is how request smuggling starts
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), Some(400));
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabcd"), Some(400));
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: +3\r\n\r\nabc"), Some(400));
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 3, 4\r\n\r\nabcd"), Some(400));
        assert_eq!(req(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 3, 3\r\n\r\nabc").unwrap().unwrap().body, b"abc");
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: gzip, chunked\r\n\r\n"), Some(501));
        assert_eq!(status_of(b"POST / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), Some(400));
        assert!(matches!(req(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\n\r\nab"), Err(Error::Io(_))), "short body");
    }

    #[test]
    fn chunked_bodies() {
        let r = req(b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n4;name=x\r\nWiki\r\n5\r\npedia\r\nE\r\n in\r\n\r\nchunks.\r\n0\r\nExpires: never\r\n\r\n").unwrap().unwrap();
        assert_eq!(r.body, b"Wikipedia in\r\n\r\nchunks.");
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n"), Some(400));
        assert_eq!(status_of(b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n0\r\n\r\n"), Some(400));
    }

    #[test]
    fn limits() {
        let small = Limits { line: 32, header_bytes: 64, headers: 3, body: 8 };
        let try_with = |b: &[u8]| read_request(&mut io::BufReader::new(b), &small).err().and_then(|e| e.status());
        assert_eq!(try_with(format!("GET /{} HTTP/1.1\r\nHost: h\r\n\r\n", "a".repeat(40)).as_bytes()), Some(414));
        assert_eq!(try_with(b"GET / HTTP/1.1\r\nHost: h\r\nA: 1\r\nB: 2\r\nC: 3\r\n\r\n"), Some(431));
        assert_eq!(try_with(format!("GET / HTTP/1.1\r\nHost: h\r\nA: {}\r\n\r\n", "x".repeat(80)).as_bytes()), Some(431));
        assert_eq!(try_with(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 9\r\n\r\n123456789"), Some(413));
        assert_eq!(try_with(b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n12345\r\n5\r\n12345\r\n0\r\n\r\n"), Some(413));
    }

    #[test]
    fn responses_on_the_wire() {
        let r = Response::html(200, "<p>ไผ่</p>").with("Set-Cookie", "phai=x\r\nInjected: yes");
        let bytes = String::from_utf8(r.to_bytes(784111777, false)).unwrap();
        assert!(bytes.starts_with("HTTP/1.1 200 OK\r\nDate: Sun, 06 Nov 1994 08:49:37 GMT\r\nServer: phaid\r\nContent-Length: 16\r\nConnection: close\r\n"), "{bytes}");
        assert!(bytes.contains("Set-Cookie: phai=xInjected: yes\r\n"), "a line break in a value never starts a new field");
        assert!(bytes.ends_with("\r\n\r\n<p>ไผ่</p>"));
        let head = String::from_utf8(r.to_bytes(0, true)).unwrap();
        assert!(head.ends_with("\r\n\r\n") && head.contains("Content-Length: 16"), "HEAD: the same fields, no body");
        let back = read_response(&mut io::BufReader::new(bytes.as_bytes()), false).unwrap();
        assert_eq!((back.status, back.body.as_slice()), (200, "<p>ไผ่</p>".as_bytes()));
        assert_eq!(error_response(&Error::UriTooLong).unwrap().status, 414);
        assert!(error_response(&Error::Io(io::ErrorKind::TimedOut.into())).is_none());
    }

    #[test]
    fn responses_read_by_the_asker() {
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n";
        assert_eq!(read_response(&mut io::BufReader::new(&chunked[..]), false).unwrap().body, b"abc");
        let to_close = b"HTTP/1.0 404 Not Found\r\nContent-Type: text/plain\r\n\r\nnot here";
        let r = read_response(&mut io::BufReader::new(&to_close[..]), false).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (404, &b"not here"[..]));
        let no_content = b"HTTP/1.1 204 No Content\r\n\r\n";
        assert!(read_response(&mut io::BufReader::new(&no_content[..]), false).unwrap().body.is_empty());
        // a ceiling: by length, by chunks, to the close; at the ceiling itself, taken
        let long = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world";
        assert!(matches!(read_response_upto(&mut io::BufReader::new(&long[..]), false, 10), Err(Error::BodyTooLarge)));
        assert_eq!(read_response_upto(&mut io::BufReader::new(&long[..]), false, 11).unwrap().body, b"hello world");
        assert!(matches!(read_response_upto(&mut io::BufReader::new(&chunked[..]), false, 2), Err(Error::BodyTooLarge)));
        assert!(matches!(read_response_upto(&mut io::BufReader::new(&to_close[..]), false, 3), Err(Error::BodyTooLarge)));
    }

    #[test]
    fn over_a_real_socket() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = io::BufReader::new(s.try_clone().unwrap());
            let q = read_request(&mut r, &Limits::default()).unwrap().unwrap();
            let mut w = s;
            Response::text(200, &format!("{} {} {}", q.method, q.path, String::from_utf8_lossy(&q.body))).write_to(&mut w, 0, false).unwrap();
        });
        let r = send(&addr, "POST", "/phai/x", &[("Content-Type", "text/plain")], b"hello").unwrap();
        t.join().unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"POST /phai/x hello"[..]));
    }

    #[test]
    fn where_an_address_is() {
        let idx = |n: &str| (n == "eth1").then_some(3);
        let (to, host) = target("[fe80::5054:ff:fe0a:901%eth1]:631", &idx).unwrap();
        assert_eq!(to.to_string(), "[fe80::5054:ff:fe0a:901%3]:631");
        assert_eq!(host, "[fe80::5054:ff:fe0a:901]:631", "no zone in the Host header");
        let (to, _) = target("[fe80::1%7]:80", &idx).unwrap();
        assert_eq!(to.to_string(), "[fe80::1%7]:80", "a zone by its index");
        assert_eq!(target("[fe80::1%eth9]:80", &idx).unwrap_err().kind(), io::ErrorKind::NotFound);
        for bad in ["[fe80::1%../x]:80", "[fe80::1%]:80", "[fe80::1%averyveryverylongname]:80", "[nonsense%eth1]:80", "[fe80::1%eth1]:x"] {
            assert_eq!(target(bad, &idx).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
        let (to, host) = target("[fd00:9::1]:631", &idx).unwrap();
        assert_eq!((to.to_string().as_str(), host.as_str()), ("[fd00:9::1]:631", "[fd00:9::1]:631"));
        let (to, host) = target("10.9.0.1:80", &idx).unwrap();
        assert_eq!((to.to_string().as_str(), host.as_str()), ("10.9.0.1:80", "10.9.0.1:80"));
        assert!(!interface_name(".."));
        assert!(interface_name("eth1") && interface_name("br-lan.10"));
    }

    /// A request's head alone: its body left on the connection, framed as it says.
    #[test]
    fn a_head_then_its_body_a_piece_at_a_time() {
        let bytes = b"POST /up HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nTrailer-A: b\r\n\r\nNEXT";
        let mut r = io::BufReader::with_capacity(3, &bytes[..]);
        let req = read_request_head(&mut r, &Limits::default()).unwrap().unwrap();
        assert!(req.body.is_empty());
        assert_eq!(request_framing(&req).unwrap(), Framing::Chunked);
        let mut body = Vec::new();
        Chunked::new(&mut r).read_to_end(&mut body).unwrap();
        assert_eq!(body, b"hello world");
        let mut rest = String::new();
        r.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "NEXT", "the trailer read, nothing after it");
        // a body far over Limits::body: the head is still read (it is passed on, not kept)
        let big = b"PUT /f HTTP/1.1\r\nHost: x\r\nContent-Length: 999999999999\r\n\r\n";
        let req = read_request_head(&mut &big[..], &Limits::default()).unwrap().unwrap();
        assert_eq!(request_framing(&req).unwrap(), Framing::Length(999_999_999_999));
        // framing errors are found with the head
        let both = b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert!(matches!(read_request_head(&mut &both[..], &Limits::default()), Err(Error::Bad(_))));
        let gzip = b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip, chunked\r\n\r\n";
        assert!(matches!(read_request_head(&mut &gzip[..], &Limits::default()), Err(Error::NotImplemented)));
        // the whole body after the head, as read_request reads it
        let small = b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc";
        let mut r = &small[..];
        let mut req = read_request_head(&mut r, &Limits::default()).unwrap().unwrap();
        read_request_body(&mut r, &mut req, &Limits::default()).unwrap();
        assert_eq!(req.body, b"abc");
    }

    /// Chunked bodies that break the grammar, or end early, are errors, never a short body.
    #[test]
    fn chunked_that_is_wrong() {
        for bad in [&b"zz\r\nabc\r\n0\r\n\r\n"[..], b"3\r\nabcd\r\n0\r\n\r\n", b"5\r\nabc", b"3\r\nabc\r\n", b"1234567890123456\r\n"] {
            let mut r = bad;
            let mut out = Vec::new();
            assert!(Chunked::new(&mut r).read_to_end(&mut out).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
        // a lone LF after a chunk and after a size line is taken (as for lines)
        let mut r = &b"3\nabc\n0\n\n"[..];
        let mut out = Vec::new();
        Chunked::new(&mut r).read_to_end(&mut out).unwrap();
        assert_eq!(out, b"abc");
    }

    /// What ChunkedWriter writes, Chunked reads back; an empty write writes no chunk (an empty
    /// chunk would end the body).
    #[test]
    fn chunked_both_ways() {
        let mut wire = Vec::new();
        let mut w = ChunkedWriter::new(&mut wire);
        w.write_all(b"one ").unwrap();
        w.write_all(b"").unwrap();
        w.write_all(&[b'x'; 70000]).unwrap();
        w.finish().unwrap();
        assert!(wire.starts_with(b"4\r\none \r\n11170\r\n"));
        assert!(wire.ends_with(b"x\r\n0\r\n\r\n"));
        let mut r = &wire[..];
        let mut out = Vec::new();
        Chunked::new(&mut r).read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 70004);
    }

    /// A response's head, and how its body is framed (RFC 9112 6.3).
    #[test]
    fn response_heads() {
        let mut r = &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"[..];
        let res = read_response_head(&mut r).unwrap();
        assert_eq!(response_framing(&res, false).unwrap(), Framing::Length(5));
        assert_eq!(response_framing(&res, true).unwrap(), Framing::None, "HEAD");
        assert_eq!(r, b"hello");
        let res = read_response_head(&mut &b"HTTP/1.0 200 OK\r\n\r\n"[..]).unwrap();
        assert_eq!(response_framing(&res, false).unwrap(), Framing::Close);
        let res = read_response_head(&mut &b"HTTP/1.1 304 Not Modified\r\nContent-Length: 9\r\n\r\n"[..]).unwrap();
        assert_eq!(response_framing(&res, false).unwrap(), Framing::None);
        let res = read_response_head(&mut &b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"[..]).unwrap();
        assert_eq!(res.status, 101);
        assert!(read_response_head(&mut &b"HTTP/1.1 99 x\r\n\r\n"[..]).is_err());
        assert!(read_response_head(&mut &b"HTTP/1.1 700 x\r\n\r\n"[..]).is_err());
        // written back: each framing as asked; a 101 keeps its connection
        let res = Response::new(200).with("Server", "t");
        let h = String::from_utf8(res.head_framed(0, Framing::Chunked)).unwrap();
        assert!(h.contains("Transfer-Encoding: chunked\r\n") && !h.contains("Content-Length") && h.contains("Connection: close"));
        let h = String::from_utf8(res.head_framed(0, Framing::Close)).unwrap();
        assert!(!h.contains("Content-Length") && !h.contains("Transfer-Encoding"));
        let h = String::from_utf8(Response::new(101).with("Upgrade", "websocket").head_framed(0, Framing::None)).unwrap();
        assert!(h.starts_with("HTTP/1.1 101 Switching Protocols\r\n") && !h.contains("Connection: close"));
    }
}

/// A TCP stream read against one deadline for the whole message, not one per read: a sender that
/// gives a byte at a time, each just inside a per-read timeout, still runs out of time (the
/// "slow" attack). Each read waits at most what is left; when nothing is left it fails `TimedOut`.
pub struct Deadline<'a> {
    stream: &'a std::net::TcpStream,
    until: std::time::Instant,
}

impl<'a> Deadline<'a> {
    pub fn new(stream: &'a std::net::TcpStream, total: std::time::Duration) -> Self {
        Deadline { stream, until: std::time::Instant::now() + total }
    }
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the message took longer than its deadline"));
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut s = self.stream;
        s.read(buf)
    }
}

/// One request from `stream`, all of it (line, fields, body) within `total`.
pub fn read_request_within(stream: &std::net::TcpStream, limits: &Limits, total: std::time::Duration) -> Result<Option<Request>, Error> {
    let mut r = io::BufReader::new(Deadline::new(stream, total));
    read_request(&mut r, limits)
}

/// Any reader (a TLS connection too) read against a deadline: past `until`, a read fails
/// `TimedOut`. Each read is bounded by the stream's own per-read timeout, so a message ends at most
/// one such timeout after `until`. `until` may be moved, e.g. later once the head is read and a
/// large body streams under its own size limits.
pub struct Within<R> {
    pub inner: R,
    pub until: std::time::Instant,
}

impl<R: Read> Within<R> {
    pub fn new(inner: R, total: std::time::Duration) -> Self {
        Within { inner, until: std::time::Instant::now() + total }
    }
}

impl<R: Read> Read for Within<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if std::time::Instant::now() >= self.until {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the message took longer than its deadline"));
        }
        self.inner.read(buf)
    }
}

impl<R: Write> Write for Within<R> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
