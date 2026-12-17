//! The asking side for a browser (phai-browser's ช11): one connection that carries one request after
//! another (RFC 9112 9.3: persistence), over whatever the caller connected (TCP, or phai-tls's
//! `Stream`). No pipelining: one request, its whole answer, then the next.
//!
//! What it bears (thought through before it was written):
//! - A server that sends interim answers without end (1xx, RFC 9110 15.2): at most
//!   [`ClientLimits::interim`], then refused. 101 (Switching Protocols) is final here: the caller
//!   asked for it.
//! - Framing that could be read two ways (request smuggling, RFC 9112 6.3 and 11.2): both
//!   Transfer-Encoding and Content-Length, two different lengths, a coding other than chunked, or
//!   Transfer-Encoding in HTTP/1.0 are refused, and a connection that met any error is never used
//!   again.
//! - Heads and bodies too big, lines that never end: [`ClientLimits`]; memory grows with what comes,
//!   never with what a length says.
//! - A request that would say something else on the wire (CR/LF in a field, a target with a space,
//!   a Host that is not one piece): refused before a byte is written.
//! - A connection the server ends: a body framed by its close (6.3 point 8) makes the connection
//!   unusable after; so do `Connection: close` (9.6) and HTTP/1.0 without keep-alive (9.3).

use crate::{check_request, read_chunked, read_exactly, read_fields, read_line, Error, Framing, Limits, Response};
use std::io::{self, BufReader, Read, Write};

/// What an answer may be at most.
#[derive(Clone, Copy, Debug)]
pub struct ClientLimits {
    /// The status line and each field line.
    pub line: usize,
    /// All the fields of one answer.
    pub head_bytes: usize,
    /// The number of fields of one answer.
    pub headers: usize,
    /// The body (after its transfer coding).
    pub body: usize,
    /// Interim (1xx) answers before the final one.
    pub interim: usize,
}

impl Default for ClientLimits {
    fn default() -> ClientLimits {
        ClientLimits { line: 16 * 1024, head_bytes: 256 * 1024, headers: 256, body: 256 << 20, interim: 16 }
    }
}

/// An answer as the connection read it: the response, and its version's minor number (0 or 1).
#[derive(Debug)]
pub struct Answer {
    pub response: Response,
    pub minor: u8,
}

/// One connection, used for one request after another while the server allows it.
pub struct Conn<S: Read + Write> {
    io: BufReader<S>,
    limits: ClientLimits,
    /// Whether another request may go on this connection.
    reusable: bool,
    /// The method of the request whose answer is to be read (`HEAD` has no body).
    asked: Option<String>,
    /// Requests sent on it so far.
    pub sent: u64,
}

impl<S: Read + Write> Conn<S> {
    pub fn new(io: S) -> Conn<S> {
        Conn::with_limits(io, ClientLimits::default())
    }

    pub fn with_limits(io: S, limits: ClientLimits) -> Conn<S> {
        Conn { io: BufReader::new(io), limits, reusable: true, asked: None, sent: 0 }
    }

    /// Whether another request may be sent on this connection (RFC 9112 9.3).
    pub fn reusable(&self) -> bool {
        self.reusable && self.asked.is_none()
    }

    pub fn get_ref(&self) -> &S {
        self.io.get_ref()
    }

    pub fn get_mut(&mut self) -> &mut S {
        self.io.get_mut()
    }

    /// Writes one request: `target` in origin form (`/path?query`), `host` the Host field (RFC 9110
    /// 7.2: `name` or `name:port`), then `headers` (not Host, Content-Length or Transfer-Encoding,
    /// which it writes itself), and `body` with its Content-Length when there is one or the method
    /// carries one. Refused when the connection may not be used, or a part would not be one piece.
    pub fn send(&mut self, method: &str, target: &str, host: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<(), Error> {
        if !self.reusable() {
            return Err(Error::Bad("this connection may not carry another request"));
        }
        check_request(method, target, headers)?;
        if host.is_empty() || host.len() > 255 + 6 || host.bytes().any(|b| b <= b' ' || b >= 0x7f || b"/#?@\\".contains(&b)) {
            return Err(Error::Bad("a host that is not one piece"));
        }
        let mut req = format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\n");
        let mut close = false;
        for (n, v) in headers {
            if n.eq_ignore_ascii_case("connection") && v.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")) {
                close = true;
            }
            req += &format!("{n}: {v}\r\n");
        }
        if !body.is_empty() || ["POST", "PUT", "PATCH"].contains(&method) {
            req += &format!("Content-Length: {}\r\n", body.len());
        }
        req += "\r\n";
        // a write that fails part way leaves the connection unusable
        self.reusable = false;
        let w = self.io.get_mut();
        w.write_all(req.as_bytes())?;
        w.write_all(body)?;
        w.flush()?;
        self.reusable = !close;
        self.asked = Some(method.to_string());
        self.sent += 1;
        Ok(())
    }

    /// Reads the final answer to the request sent (interim 1xx answers read and dropped, 101
    /// returned), its body whole within the limits, and learns whether the connection may be used
    /// again. Any error leaves it unusable.
    pub fn answer(&mut self) -> Result<Answer, Error> {
        let Some(method) = self.asked.take() else { return Err(Error::Bad("no request was sent")) };
        let r = self.read_answer(&method);
        if r.is_err() {
            self.reusable = false;
        }
        r
    }

    /// `send` then `answer`.
    pub fn exchange(&mut self, method: &str, target: &str, host: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Answer, Error> {
        self.send(method, target, host, headers, body)?;
        self.answer()
    }

    fn read_answer(&mut self, method: &str) -> Result<Answer, Error> {
        let l = &self.limits;
        let limits = Limits { line: l.line, header_bytes: l.head_bytes, headers: l.headers, body: l.body };
        let mut interim = 0;
        loop {
            let line = read_line(&mut self.io, limits.line, || Error::HeadersTooLarge)?.ok_or_else(|| Error::Io(io::ErrorKind::UnexpectedEof.into()))?;
            let (minor, status) = status_line(&line)?;
            let headers = read_fields(&mut self.io, &limits)?;
            if (100..200).contains(&status) && status != 101 {
                // RFC 9110 15.2: an interim answer, the final one still to come
                interim += 1;
                if interim > self.limits.interim {
                    return Err(Error::Bad("too many interim (1xx) answers"));
                }
                continue;
            }
            let mut res = Response { status, headers, body: Vec::new() };
            let framing = crate::response_framing(&res, method == "HEAD")?;
            if framing == Framing::Chunked && minor == 0 {
                return Err(Error::Bad("Transfer-Encoding in HTTP/1.0"));
            }
            match framing {
                Framing::None => {}
                Framing::Length(n) => {
                    if n > limits.body as u64 {
                        return Err(Error::BodyTooLarge);
                    }
                    let mut body = Vec::with_capacity((n as usize).min(64 * 1024));
                    read_exactly(&mut self.io, n, &mut body)?;
                    res.body = body;
                }
                Framing::Chunked => res.body = read_chunked(&mut self.io, limits.body, &limits)?,
                Framing::Close => {
                    // 6.3 point 8: the body is all that comes until the server closes
                    (&mut self.io).take(limits.body as u64 + 1).read_to_end(&mut res.body)?;
                    if res.body.len() > limits.body {
                        return Err(Error::BodyTooLarge);
                    }
                    self.reusable = false;
                }
            }
            // 9.3: HTTP/1.1 persists unless either side says close; HTTP/1.0 only with keep-alive;
            // 101 hands the connection to another protocol
            let tokens = |v: &str| v.split(',').map(|t| t.trim().to_ascii_lowercase()).collect::<Vec<_>>();
            let conn: Vec<String> = res.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| tokens(v)).collect();
            let persists = if minor == 1 { !conn.iter().any(|t| t == "close") } else { conn.iter().any(|t| t == "keep-alive") && !conn.iter().any(|t| t == "close") };
            if !persists || status == 101 {
                self.reusable = false;
            }
            return Ok(Answer { response: res, minor });
        }
    }
}

/// A status line (RFC 9112 4): `HTTP/1.x DDD reason`; the minor version and the code.
fn status_line(line: &[u8]) -> Result<(u8, u16), Error> {
    let minor = match line.get(..9) {
        Some(b"HTTP/1.1 ") => 1,
        Some(b"HTTP/1.0 ") => 0,
        Some(v) if v.starts_with(b"HTTP/") => return Err(Error::Version),
        _ => return Err(Error::Bad("not a status line")),
    };
    let code = line.get(9..12).ok_or(Error::Bad("a status code that is not three digits"))?;
    if !code.iter().all(u8::is_ascii_digit) || line.get(12).is_some_and(|&b| b != b' ') {
        return Err(Error::Bad("a status code that is not three digits"));
    }
    let status = (code[0] - b'0') as u16 * 100 + (code[1] - b'0') as u16 * 10 + (code[2] - b'0') as u16;
    if !(100..600).contains(&status) {
        return Err(Error::Bad("a status code out of range"));
    }
    // the reason phrase: any text, no control characters but tab (4)
    if line.get(13..).unwrap_or(&[]).iter().any(|&b| crate::is_field_ctl(b)) {
        return Err(Error::Bad("a control character in the reason phrase"));
    }
    Ok((minor, status))
}

/// Codings stacked on one body at most (`Content-Encoding: gzip, br`): more is refused, so no body
/// is made of layer upon layer to cost time.
pub const CODINGS_MAX: usize = 2;

/// The body with its Content-Encoding undone (RFC 9110 8.4: listed in the order applied, so undone
/// last first), at most `limit` bytes after each step: gzip, x-gzip, deflate, br, zstd, identity.
/// A coding not known, more than [`CODINGS_MAX`], a body that does not decode or grows past `limit`
/// (a "zip bomb") is an error, never a body passed on as if it had been read. With no
/// Content-Encoding the body is given back as it is.
pub fn decode(res: &Response, limit: u64) -> Result<Vec<u8>, Error> {
    use phai_gzip::{decoder, Coding};
    let mut codings = Vec::new();
    for (_, v) in res.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("content-encoding")) {
        for t in v.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            let c = Coding::from_token(t).ok_or(Error::Bad("a content coding not known"))?;
            if c != Coding::Identity {
                codings.push(c);
            }
            if codings.len() > CODINGS_MAX {
                return Err(Error::Bad("too many content codings"));
            }
        }
    }
    if res.body.len() as u64 > limit && codings.is_empty() {
        return Err(Error::BodyTooLarge);
    }
    let mut body = res.body.clone();
    for c in codings.into_iter().rev() {
        let mut out = Vec::new();
        decoder(c, body.as_slice(), limit)
            .read_to_end(&mut out).map_err(|e| match e.get_ref().and_then(|x| x.downcast_ref::<phai_gzip::Error>()) {
            Some(phai_gzip::Error::TooBig) => Error::BodyTooLarge,
            _ => Error::Bad("a body that does not decode"),
        })?;
        body = out;
    }
    Ok(body)
}
