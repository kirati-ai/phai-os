//! STARTTLS: the plain words a mail server wants before TLS starts on the same connection.
//! SMTP from RFC 3207 (replies from RFC 5321 4.2), IMAP from RFC 9051 6.2.1 (and RFC 3501), POP3's
//! STLS from RFC 2595 4. Each function leaves the stream exactly where TLS begins: lines are read a
//! byte at a time, so nothing of the server's TLS is taken by mistake (RFC 3207 5 also forbids a
//! client to send anything more before TLS).
//!
//! After TLS starts the client must forget what it learned before (RFC 3207 4.2): SMTP says EHLO
//! again, IMAP asks CAPABILITY again.

use crate::Error;
use std::io::{Read, Write};

/// The longest line accepted from the server (RFC 5321 4.5.3.1.5 allows 512 for SMTP replies;
/// IMAP greetings carry capabilities, so more room).
const MAX_LINE: usize = 8192;

/// Reads one line ending in CRLF (or LF), without the line end.
pub fn read_line<S: Read>(io: &mut S) -> Result<String, Error> {
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    loop {
        if io.read(&mut b)? == 0 {
            return Err(Error::StartTls("the server closed the connection".into()));
        }
        if b[0] == b'\n' {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(String::from_utf8_lossy(&line).into_owned());
        }
        line.push(b[0]);
        if line.len() > MAX_LINE {
            return Err(Error::StartTls("a line from the server is too long".into()));
        }
    }
}

/// An SMTP reply (RFC 5321 4.2): its code and its lines' text. "250-..." lines continue it,
/// "250 ..." ends it.
pub fn smtp_reply<S: Read>(io: &mut S) -> Result<(u16, Vec<String>), Error> {
    let mut lines = Vec::new();
    loop {
        let l = read_line(io)?;
        let code = l.get(..3).and_then(|c| c.parse::<u16>().ok()).ok_or_else(|| Error::StartTls(format!("not an SMTP reply: {l}")))?;
        let more = l.as_bytes().get(3) == Some(&b'-');
        lines.push(l.get(4..).unwrap_or("").to_string());
        if !more {
            return Ok((code, lines));
        }
    }
}

/// SMTP up to TLS: the greeting (220), EHLO, STARTTLS (220 "ready to start TLS"). `me` is this
/// computer's name for EHLO (RFC 5321 4.1.1.1; a domain or an address literal like "[127.0.0.1]").
/// Gives back the EHLO lines from before TLS (only to show; they must be asked again after).
pub fn smtp<S: Read + Write>(io: &mut S, me: &str) -> Result<Vec<String>, Error> {
    let (code, greet) = smtp_reply(io)?;
    if code != 220 {
        return Err(Error::StartTls(format!("SMTP greeting {code} {}", greet.join(" / "))));
    }
    write!(io, "EHLO {me}\r\n")?;
    io.flush()?;
    let (code, ehlo) = smtp_reply(io)?;
    if code != 250 {
        return Err(Error::StartTls(format!("EHLO answered {code} {}", ehlo.join(" / "))));
    }
    if !ehlo.iter().skip(1).any(|l| l.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("STARTTLS"))) {
        return Err(Error::StartTls("the SMTP server does not offer STARTTLS".into()));
    }
    io.write_all(b"STARTTLS\r\n")?;
    io.flush()?;
    let (code, text) = smtp_reply(io)?;
    if code != 220 {
        return Err(Error::StartTls(format!("STARTTLS answered {code} {}", text.join(" / "))));
    }
    Ok(ehlo)
}

/// IMAP up to TLS: the greeting ("* OK"), then `tag STARTTLS` and its tagged OK (RFC 9051 6.2.1).
/// Untagged lines before the tagged answer are skipped. Gives back the greeting.
pub fn imap<S: Read + Write>(io: &mut S) -> Result<String, Error> {
    let greet = read_line(io)?;
    if !greet.to_ascii_uppercase().starts_with("* OK") {
        // "* PREAUTH" means already logged in, where STARTTLS is not allowed; "* BYE" is a refusal
        return Err(Error::StartTls(format!("IMAP greeting: {greet}")));
    }
    io.write_all(b"P1 STARTTLS\r\n")?;
    io.flush()?;
    loop {
        let l = read_line(io)?;
        if let Some(rest) = l.strip_prefix("P1 ") {
            if rest.to_ascii_uppercase().starts_with("OK") {
                return Ok(greet);
            }
            return Err(Error::StartTls(format!("STARTTLS answered {rest}")));
        }
    }
}

/// POP3 up to TLS: the greeting ("+OK"), STLS, "+OK" (RFC 2595 4). Gives back the greeting.
pub fn pop3<S: Read + Write>(io: &mut S) -> Result<String, Error> {
    let greet = read_line(io)?;
    if !greet.starts_with("+OK") {
        return Err(Error::StartTls(format!("POP3 greeting: {greet}")));
    }
    io.write_all(b"STLS\r\n")?;
    io.flush()?;
    let l = read_line(io)?;
    if !l.starts_with("+OK") {
        return Err(Error::StartTls(format!("STLS answered {l}")));
    }
    Ok(greet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    /// A server that answers from a script, keeping what the client wrote; reads come a few bytes
    /// at a time, as a network gives them.
    struct Script {
        from_server: Vec<u8>,
        at: usize,
        sent: Vec<u8>,
    }

    impl Script {
        fn new(s: &[u8]) -> Script {
            Script { from_server: s.to_vec(), at: 0, sent: Vec::new() }
        }
        fn left(&self) -> &[u8] {
            &self.from_server[self.at..]
        }
    }

    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(3).min(self.from_server.len() - self.at);
            buf[..n].copy_from_slice(&self.from_server[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
    }

    impl Write for Script {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The exchange of RFC 3207 5 (its example), with a multi-line EHLO reply; the TLS bytes that
    /// follow are left untouched.
    #[test]
    fn smtp_as_rfc3207() {
        let mut s = Script::new(b"220 mail.imc.org SMTP service ready\r\n250-mail.imc.org offers a warm hug of welcome\r\n250-8BITMIME\r\n250-STARTTLS\r\n250 DSN\r\n220 Go ahead\r\n\x16\x03\x03");
        let ehlo = smtp(&mut s, "mail.example.com").unwrap();
        assert_eq!(s.sent, b"EHLO mail.example.com\r\nSTARTTLS\r\n");
        assert_eq!(ehlo, ["mail.imc.org offers a warm hug of welcome", "8BITMIME", "STARTTLS", "DSN"]);
        assert_eq!(s.left(), b"\x16\x03\x03", "nothing of TLS read");
    }

    #[test]
    fn smtp_without_starttls_is_refused() {
        let mut s = Script::new(b"220 x ESMTP\r\n250-x\r\n250 AUTH PLAIN\r\n");
        assert!(matches!(smtp(&mut s, "me"), Err(Error::StartTls(_))));
        assert_eq!(s.sent, b"EHLO me\r\n", "STARTTLS is not sent to a server that did not offer it");
        let mut s = Script::new(b"554 no service\r\n");
        assert!(smtp(&mut s, "me").is_err());
    }

    /// RFC 9051 6.2.1's example: the greeting, STARTTLS, the tagged OK.
    #[test]
    fn imap_as_rfc9051() {
        let mut s = Script::new(b"* OK [CAPABILITY IMAP4rev2 STARTTLS LOGINDISABLED] IMAP4rev2 Service Ready\r\nP1 OK Begin TLS negotiation now\r\n\x16");
        let greet = imap(&mut s).unwrap();
        assert!(greet.contains("STARTTLS"));
        assert_eq!(s.sent, b"P1 STARTTLS\r\n");
        assert_eq!(s.left(), b"\x16");
        let mut s = Script::new(b"* OK hi\r\nP1 BAD unknown command\r\n");
        assert!(imap(&mut s).is_err());
        let mut s = Script::new(b"* BYE go away\r\n");
        assert!(imap(&mut s).is_err());
    }

    #[test]
    fn pop3_as_rfc2595() {
        let mut s = Script::new(b"+OK POP3 server ready\r\n+OK Begin TLS negotiation\r\n\x16");
        pop3(&mut s).unwrap();
        assert_eq!(s.sent, b"STLS\r\n");
        assert_eq!(s.left(), b"\x16");
        let mut s = Script::new(b"+OK ready\r\n-ERR command not permitted\r\n");
        assert!(pop3(&mut s).is_err());
    }

    #[test]
    fn a_line_never_ends_and_is_refused() {
        let mut s = Script::new(&[b'a'; MAX_LINE + 10]);
        assert!(read_line(&mut s).is_err());
    }
}
