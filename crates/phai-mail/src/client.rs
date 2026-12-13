//! The sending side of SMTP (RFC 5321), for mail going out of the office (docs/mail.md ม3).
//! Generic over the stream, so a whole transfer is tested on bytes; connecting, TLS and DNS are
//! the caller's.
//!
//! What it bears: a server that never stops talking (a reply at most 100 lines of 2,000 octets),
//! one that waits forever (the caller's read timeouts, RFC 5321 4.5.3.2), a reply code that is no
//! code, a server that takes some recipients and not others, SIZE smaller than the message,
//! no 8BITMIME for an 8-bit message and no SMTPUTF8 for a Thai address (both permanent: sending
//! anyway would change the message on the way, RFC 6152 3, RFC 6531 3.2).

use std::io::{self, Read, Write};

const REPLY_LINES: usize = 100;
const LINE_MAX: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub code: u16,
    pub lines: Vec<String>,
}

impl Reply {
    /// The reply as one line, for logs and notifications ("550 5.1.1 No such user").
    pub fn text(&self) -> String {
        format!("{} {}", self.code, self.lines.join(" / ")).chars().take(900).collect()
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.code)
    }
    pub fn permanent(&self) -> bool {
        (500..600).contains(&self.code)
    }
}

/// What became of one recipient.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Sent(String),
    /// Try again later.
    Later(String, u16),
    /// Never: the sender is told.
    Never(String, u16),
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Caps {
    pub starttls: bool,
    pub eight_bit: bool,
    pub utf8: bool,
    pub size: Option<u64>,
    pub pipelining: bool,
}

pub struct Client<C> {
    io: C,
    buf: Vec<u8>,
    at: usize,
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

impl<C: Read + Write> Client<C> {
    pub fn new(io: C) -> Client<C> {
        Client { io, buf: Vec::new(), at: 0 }
    }

    /// The stream back, for TLS (STARTTLS); refused when the server said more than it should.
    pub fn into_inner(self) -> io::Result<C> {
        if self.at < self.buf.len() {
            return Err(bad("the server sent bytes before TLS began"));
        }
        Ok(self.io)
    }

    pub fn get_mut(&mut self) -> &mut C {
        &mut self.io
    }

    fn line(&mut self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if self.at >= self.buf.len() {
                self.buf.clear();
                self.at = 0;
                let mut chunk = [0u8; 4096];
                let n = self.io.read(&mut chunk)?;
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the server closed the connection"));
                }
                self.buf.extend_from_slice(&chunk[..n]);
            }
            let rest = &self.buf[self.at..];
            match rest.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    out.extend_from_slice(&rest[..i]);
                    self.at += i + 1;
                    if out.last() == Some(&b'\r') {
                        out.pop();
                    }
                    return Ok(out);
                }
                None => {
                    out.extend_from_slice(rest);
                    self.at = self.buf.len();
                }
            }
            if out.len() > LINE_MAX {
                return Err(bad("a reply line too long"));
            }
        }
    }

    /// One whole reply (its continuation lines `250-...` then `250 ...`).
    pub fn reply(&mut self) -> io::Result<Reply> {
        let mut lines = Vec::new();
        let mut code = None;
        loop {
            let l = self.line()?;
            if l.len() < 3 || l.len() > LINE_MAX {
                return Err(bad("not an SMTP reply"));
            }
            let c: u16 = std::str::from_utf8(&l[..3]).ok().and_then(|c| c.parse().ok()).filter(|c| (200..600).contains(c)).ok_or_else(|| bad("not an SMTP reply"))?;
            if code.is_some_and(|x| x != c) {
                return Err(bad("a reply's lines with different codes"));
            }
            code = Some(c);
            let more = l.get(3) == Some(&b'-');
            lines.push(String::from_utf8_lossy(l.get(4..).unwrap_or(b"")).into_owned());
            if lines.len() > REPLY_LINES {
                return Err(bad("a reply too long"));
            }
            if !more {
                return Ok(Reply { code: c, lines });
            }
        }
    }

    pub fn send(&mut self, line: &str) -> io::Result<()> {
        self.io.write_all(line.as_bytes())?;
        self.io.write_all(b"\r\n")?;
        self.io.flush()
    }

    pub fn command(&mut self, line: &str) -> io::Result<Reply> {
        self.send(line)?;
        self.reply()
    }

    /// EHLO (HELO when EHLO is not known) and what the server can do.
    pub fn hello(&mut self, name: &str) -> io::Result<(Reply, Caps)> {
        let r = self.command(&format!("EHLO {name}"))?;
        if !r.ok() {
            let h = self.command(&format!("HELO {name}"))?;
            return Ok((h, Caps::default()));
        }
        let mut c = Caps::default();
        for l in r.lines.iter().skip(1) {
            let mut w = l.split_whitespace();
            match w.next().unwrap_or("").to_ascii_uppercase().as_str() {
                "STARTTLS" => c.starttls = true,
                "8BITMIME" => c.eight_bit = true,
                "SMTPUTF8" => c.utf8 = true,
                "PIPELINING" => c.pipelining = true,
                "SIZE" => c.size = w.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0),
                _ => {}
            }
        }
        Ok((r, c))
    }

    /// One message to `rcpts`: what became of each, in their order. `message` is the whole
    /// message with CRLF line ends (dot-stuffed here).
    pub fn transfer(&mut self, caps: &Caps, from: &str, rcpts: &[String], message: &mut dyn Read, size: u64, eight_bit: bool) -> io::Result<Vec<Outcome>> {
        let utf8 = !from.is_ascii() || rcpts.iter().any(|r| !r.is_ascii());
        let all = |o: Outcome| vec![o; rcpts.len()];
        if utf8 && !caps.utf8 {
            return Ok(all(Outcome::Never("5.6.7 The receiving server cannot take Thai (non-ASCII) addresses (no SMTPUTF8)".into(), 0)));
        }
        if eight_bit && !caps.eight_bit && !caps.utf8 {
            return Ok(all(Outcome::Never("5.6.3 The receiving server cannot take 8-bit text (no 8BITMIME)".into(), 0)));
        }
        if let Some(max) = caps.size {
            if size > max {
                return Ok(all(Outcome::Never(format!("5.3.4 The message ({size} bytes) is larger than the receiving server takes ({max})"), 552)));
            }
        }
        let mut params = String::new();
        if caps.size.is_some() {
            params += &format!(" SIZE={size}");
        }
        if eight_bit && caps.eight_bit {
            params += " BODY=8BITMIME";
        }
        if utf8 {
            params += " SMTPUTF8";
        }
        let r = self.command(&format!("MAIL FROM:<{from}>{params}"))?;
        if !r.ok() {
            let o = if r.permanent() { Outcome::Never(r.text(), r.code) } else { Outcome::Later(r.text(), r.code) };
            let _ = self.command("RSET");
            return Ok(all(o));
        }
        let mut out: Vec<Option<Outcome>> = Vec::with_capacity(rcpts.len());
        let mut any = false;
        for to in rcpts {
            let r = self.command(&format!("RCPT TO:<{to}>"))?;
            if r.ok() {
                any = true;
                out.push(None);
            } else if r.permanent() {
                out.push(Some(Outcome::Never(r.text(), r.code)));
            } else {
                out.push(Some(Outcome::Later(r.text(), r.code)));
            }
        }
        if !any {
            let _ = self.command("RSET");
            return Ok(out.into_iter().map(|o| o.expect("refused")).collect());
        }
        let r = self.command("DATA")?;
        if r.code != 354 {
            let o = if r.permanent() { Outcome::Never(r.text(), r.code) } else { Outcome::Later(r.text(), r.code) };
            let _ = self.command("RSET");
            return Ok(out.into_iter().map(|x| x.unwrap_or_else(|| o.clone())).collect());
        }
        self.write_message(message)?;
        let r = self.command(".")?;
        let done = if r.ok() {
            Outcome::Sent(r.text())
        } else if r.permanent() {
            Outcome::Never(r.text(), r.code)
        } else {
            Outcome::Later(r.text(), r.code)
        };
        Ok(out.into_iter().map(|x| x.unwrap_or_else(|| done.clone())).collect())
    }

    /// The message line by line: a line starting with '.' gets one more (RFC 5321 4.5.2); a
    /// last line without its end gets one.
    fn write_message(&mut self, m: &mut dyn Read) -> io::Result<()> {
        let mut out = Vec::with_capacity(64 << 10);
        let mut at_start = true;
        let mut last = b'\n';
        let mut chunk = vec![0u8; 32 << 10];
        loop {
            let n = m.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            for &b in &chunk[..n] {
                if at_start && b == b'.' {
                    out.push(b'.');
                }
                out.push(b);
                at_start = b == b'\n';
                last = b;
            }
            if out.len() >= 48 << 10 {
                self.io.write_all(&out)?;
                out.clear();
            }
        }
        if last != b'\n' {
            out.extend_from_slice(b"\r\n");
        }
        self.io.write_all(&out)?;
        self.io.flush()
    }

    pub fn quit(&mut self) {
        let _ = self.command("QUIT");
    }
}

/// Has the message any byte above 127 (needs 8BITMIME)?
pub fn eight_bit(m: &mut dyn Read) -> io::Result<bool> {
    let mut chunk = vec![0u8; 32 << 10];
    loop {
        let n = m.read(&mut chunk)?;
        if n == 0 {
            return Ok(false);
        }
        if chunk[..n].iter().any(|&b| b > 127) {
            return Ok(true);
        }
    }
}
