//! One SMTP connection, the receiving side (RFC 5321; docs/mail.md ม1). Generic over the stream,
//! so the whole conversation is tested on bytes: commands in, replies out, messages into a
//! [`Store`]. Port 25 takes mail for the office's own domains only (never an open relay).
//!
//! What could go wrong, and what is done (docs/mail.md, "ขีดจำกัด"):
//! - a command line over 512 octets or a text line over 1000 (4.5.3.1): read to its end and
//!   refused; nothing grows without bound;
//! - a message over the size: counted while it comes, not kept, refused at its end (552);
//! - a bare CR or LF in the message (the "SMTP smuggling" of 2023, 2.3.8 forbids them): the
//!   connection ends with 521, so no other server can read a different end of the message;
//! - bytes sent after STARTTLS before TLS begins (RFC 3207 5, the injection of 2011): the
//!   connection ends;
//! - commands out of order, unknown or wrong: 503 / 500 / 501, and 20 of them end the connection;
//! - too slow: 5 minutes for a command, 10 for a line of a message, 30 for the whole connection.

use crate::addr::{self, Mailbox, Problem};
use crate::book::{Book, Lookup};
use crate::settings::Settings;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::time::{Duration, Instant};

pub const COMMAND_MAX: usize = 512;
pub const TEXT_MAX: usize = 1000;
pub const MAX_RECIPIENTS: usize = 100;
pub const MAX_BAD: u32 = 20;
pub const COMMAND_WAIT: Duration = Duration::from_secs(5 * 60);
pub const DATA_WAIT: Duration = Duration::from_secs(10 * 60);
pub const SESSION_MAX: Duration = Duration::from_secs(30 * 60);

/// A stream that can be told how long a read may wait (a socket's SO_RCVTIMEO).
pub trait Conn: Read + Write {
    fn set_wait(&mut self, _: Duration) {}
}

/// Where a received message goes.
pub trait Store {
    /// Is there room for more mail now (free disk)?
    fn room(&self) -> bool;
    /// A message being written; dropped without [`Draft::finish`], it is gone.
    fn draft(&self) -> Result<Box<dyn Draft>, String>;
}

pub trait Draft {
    fn write(&mut self, b: &[u8]) -> io::Result<()>;
    /// Into every box (logins); its name back.
    fn finish(self: Box<Self>, boxes: &[String]) -> Result<String, String>;
}

/// What a connection needs besides its stream.
pub struct Ctx<'a> {
    pub settings: &'a Settings,
    pub book: &'a Book,
    pub store: &'a dyn Store,
    pub peer: IpAddr,
    /// TLS can be started (a certificate is loaded).
    pub tls_ready: bool,
    /// Seconds since 1970 and the local offset from UTC in seconds.
    pub clock: &'a dyn Fn() -> (i64, i32),
    pub log: &'a dyn Fn(&str),
}

/// How a connection ended.
pub enum End<C> {
    Quit,
    Closed,
    /// STARTTLS was answered 220: TLS begins on the stream, then [`serve`] again with `tls` true.
    StartTls(C),
}

enum Ending {
    CrLf,
    /// A bare LF, or a CR not followed by LF inside the line.
    Bare,
    TooLong,
}

/// Lines read through a buffer that is given back empty (STARTTLS).
struct Lines<C> {
    io: C,
    buf: Vec<u8>,
    at: usize,
}

impl<C: Conn> Lines<C> {
    fn fill(&mut self) -> io::Result<bool> {
        if self.at >= self.buf.len() {
            self.buf.clear();
            self.at = 0;
        }
        let mut chunk = [0u8; 4096];
        let n = self.io.read(&mut chunk)?;
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    }

    /// A line without its ending, at most `max` octets with it; Ok(None) at the end of input.
    fn line(&mut self, max: usize) -> io::Result<Option<(Vec<u8>, Ending)>> {
        let mut out = Vec::new();
        let mut long = false;
        loop {
            if self.at >= self.buf.len() && !self.fill()? {
                return Ok(None);
            }
            let rest = &self.buf[self.at..];
            match rest.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    if !long {
                        out.extend_from_slice(&rest[..=i]);
                    }
                    self.at += i + 1;
                    if long || out.len() > max {
                        return Ok(Some((Vec::new(), Ending::TooLong)));
                    }
                    out.pop();
                    let crlf = out.last() == Some(&b'\r');
                    if crlf {
                        out.pop();
                    }
                    let bare = !crlf || out.contains(&b'\r');
                    return Ok(Some((out, if bare { Ending::Bare } else { Ending::CrLf })));
                }
                None => {
                    if !long {
                        out.extend_from_slice(rest);
                        if out.len() > max {
                            long = true;
                            out = Vec::new();
                        }
                    }
                    self.at = self.buf.len();
                }
            }
        }
    }

    fn buffered(&self) -> bool {
        self.at < self.buf.len()
    }

    fn send(&mut self, reply: &str) -> io::Result<()> {
        self.io.write_all(reply.as_bytes())?;
        self.io.flush()
    }
}

#[derive(Default)]
struct Txn {
    /// Some(None): the null reverse path.
    from: Option<Option<Mailbox>>,
    utf8: bool,
    rcpts: Vec<Mailbox>,
    boxes: Vec<String>,
}

/// RFC 5322 3.3's date: `Sun, 13 Dec 2026 10:00:01 +0700`.
pub fn date(unix: i64, offset: i32) -> String {
    let t = unix + offset as i64;
    let days = t.div_euclid(86400);
    let s = t.rem_euclid(86400);
    let (y, m, d) = phai_sys::tz::civil_from_days(days);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    let sign = if offset < 0 { '-' } else { '+' };
    let o = offset.unsigned_abs() / 60;
    format!("{wd}, {d} {mon} {y} {:02}:{:02}:{:02} {sign}{:02}{:02}", s / 3600, s % 3600 / 60, s % 60, o / 60, o % 60)
}

/// A HELO/EHLO name as written into Received: (no control characters, no parentheses that would
/// end the comment, at most 255).
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && *c != '(' && *c != ')').take(255).collect()
}

fn ip_text(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => format!("IPv6:{a}"),
        },
    }
}

/// The conversation on one stream. `tls`: TLS is already on (after STARTTLS).
pub fn serve<C: Conn>(io: C, ctx: &Ctx, tls: bool) -> io::Result<End<C>> {
    let started = Instant::now();
    let mut l = Lines { io, buf: Vec::new(), at: 0 };
    let host = ctx.settings.hostname.clone();
    if !tls {
        l.send(&format!("220 {host} ESMTP Phai Mail\r\n"))?;
    }
    let mut helo: Option<(String, bool)> = None;
    let mut t = Txn::default();
    let mut bad = 0u32;
    loop {
        if started.elapsed() > SESSION_MAX {
            l.send("421 4.4.2 Connection open too long\r\n")?;
            return Ok(End::Closed);
        }
        l.io.set_wait(COMMAND_WAIT);
        let Some((raw, ending)) = l.line(COMMAND_MAX)? else { return Ok(End::Closed) };
        let reply: String = match ending {
            Ending::TooLong => "500 5.5.2 Line too long\r\n".into(),
            _ => match std::str::from_utf8(&raw) {
                Err(_) => "500 5.5.2 Not UTF-8\r\n".into(),
                Ok(line) => {
                    let (verb, arg) = match line.split_once(' ') {
                        Some((v, a)) => (v.to_ascii_uppercase(), a),
                        None => (line.to_ascii_uppercase(), ""),
                    };
                    match verb.as_str() {
                        "EHLO" | "HELO" => {
                            let name = arg.trim();
                            if name.is_empty() {
                                "501 5.5.4 A name is needed\r\n".into()
                            } else {
                                t = Txn::default();
                                let esmtp = verb == "EHLO";
                                helo = Some((clean(name), esmtp));
                                if esmtp {
                                    let mut r = format!("250-{host} Hello {}\r\n250-PIPELINING\r\n250-SIZE {}\r\n250-8BITMIME\r\n250-ENHANCEDSTATUSCODES\r\n", ip_text(ctx.peer), ctx.settings.max_size);
                                    if ctx.tls_ready && !tls {
                                        r += "250-STARTTLS\r\n";
                                    }
                                    r += "250 SMTPUTF8\r\n";
                                    r
                                } else {
                                    format!("250 {host}\r\n")
                                }
                            }
                        }
                        "STARTTLS" => {
                            if !arg.is_empty() {
                                "501 5.5.4 STARTTLS takes nothing\r\n".into()
                            } else if tls {
                                "503 5.5.1 TLS is already on\r\n".into()
                            } else if !ctx.tls_ready {
                                "454 4.7.0 TLS not available now\r\n".into()
                            } else {
                                l.send("220 2.0.0 Ready to start TLS\r\n")?;
                                if l.buffered() {
                                    // bytes sent before TLS could be taken as said after it (RFC 3207 5)
                                    (ctx.log)(&format!("{}: bytes after STARTTLS before TLS: closed", ctx.peer));
                                    return Ok(End::Closed);
                                }
                                return Ok(End::StartTls(l.io));
                            }
                        }
                        "MAIL" => match (&helo, &t.from) {
                            (None, _) => "503 5.5.1 EHLO or HELO first\r\n".into(),
                            (_, Some(_)) => "503 5.5.1 MAIL already given (RSET first)\r\n".into(),
                            _ => mail(arg, ctx, &mut t, helo.as_ref().is_some_and(|h| h.1)),
                        },
                        "RCPT" => {
                            if t.from.is_none() {
                                "503 5.5.1 MAIL first\r\n".into()
                            } else {
                                rcpt(arg, ctx, &mut t)
                            }
                        }
                        "DATA" => {
                            if !arg.is_empty() {
                                "501 5.5.4 DATA takes nothing\r\n".into()
                            } else if t.from.is_none() {
                                "503 5.5.1 MAIL first\r\n".into()
                            } else if t.boxes.is_empty() {
                                "554 5.5.1 No valid recipients\r\n".into()
                            } else {
                                match data(&mut l, ctx, &t, helo.as_ref(), tls)? {
                                    DataEnd::Reply(r) => {
                                        t = Txn::default();
                                        r
                                    }
                                    DataEnd::Gone => return Ok(End::Closed),
                                    DataEnd::Bare => {
                                        l.send("521 5.5.2 Bare CR or LF in the message (RFC 5321 2.3.8)\r\n")?;
                                        return Ok(End::Closed);
                                    }
                                }
                            }
                        }
                        "RSET" => {
                            t = Txn::default();
                            "250 2.0.0 Ok\r\n".into()
                        }
                        "NOOP" => "250 2.0.0 Ok\r\n".into(),
                        // never says whether a name is real (RFC 5321 3.5.3)
                        "VRFY" => "252 2.5.0 Send the mail and it will be tried\r\n".into(),
                        "EXPN" => "502 5.5.1 Lists are not shown\r\n".into(),
                        "HELP" => "214 2.0.0 Phai Mail: EHLO MAIL RCPT DATA RSET NOOP QUIT STARTTLS\r\n".into(),
                        "QUIT" => {
                            l.send(&format!("221 2.0.0 {host} Bye\r\n"))?;
                            return Ok(End::Quit);
                        }
                        _ => "500 5.5.2 Unknown command\r\n".into(),
                    }
                }
            },
        };
        if reply.starts_with("50") {
            bad += 1;
            if bad >= MAX_BAD {
                l.send("421 4.7.0 Too many wrong commands\r\n")?;
                return Ok(End::Closed);
            }
        }
        l.send(&reply)?;
    }
}

fn path_problem(p: Problem, what: &str) -> String {
    match p {
        Problem::TooLong => format!("501 5.5.4 The {what} address is too long\r\n"),
        Problem::Syntax if what == "sender" => "501 5.1.7 The sender's address is not right\r\n".into(),
        Problem::Syntax => "501 5.1.3 The recipient's address is not right\r\n".into(),
    }
}

fn mail(arg: &str, ctx: &Ctx, t: &mut Txn, esmtp: bool) -> String {
    let Some(arg) = arg.get(..5).filter(|p| p.eq_ignore_ascii_case("FROM:")).map(|_| &arg[5..]) else {
        return "501 5.5.4 MAIL FROM:<address>\r\n".into();
    };
    let (path, params) = match addr::split_args(arg) {
        Ok(x) => x,
        Err(p) => return path_problem(p, "sender"),
    };
    let mut utf8 = false;
    for (k, v) in &params {
        if !esmtp {
            return "555 5.5.4 Parameters need EHLO\r\n".into();
        }
        match (k.as_str(), v.as_deref()) {
            ("SIZE", Some(n)) => match n.parse::<u64>() {
                Ok(n) if n > ctx.settings.max_size => return format!("552 5.3.4 Larger than {} bytes\r\n", ctx.settings.max_size),
                Ok(_) => {}
                Err(_) => return "501 5.5.4 SIZE is a number\r\n".into(),
            },
            ("BODY", Some(b)) if b.eq_ignore_ascii_case("7BIT") || b.eq_ignore_ascii_case("8BITMIME") => {}
            ("SMTPUTF8", None) => utf8 = true,
            _ => return format!("555 5.5.4 Parameter not known: {k}\r\n"),
        }
    }
    let from = match addr::parse_path(path) {
        Ok(f) => f,
        Err(p) => return path_problem(p, "sender"),
    };
    if from.as_ref().is_some_and(|m| m.utf8()) && !utf8 {
        return "553 5.6.7 A Thai or other non-ASCII address needs SMTPUTF8\r\n".into();
    }
    if !ctx.store.room() {
        return "452 4.3.1 Not enough disk space now, try later\r\n".into();
    }
    t.from = Some(from);
    t.utf8 = utf8;
    "250 2.1.0 Ok\r\n".into()
}

fn rcpt(arg: &str, ctx: &Ctx, t: &mut Txn) -> String {
    let Some(arg) = arg.get(..3).filter(|p| p.eq_ignore_ascii_case("TO:")).map(|_| &arg[3..]) else {
        return "501 5.5.4 RCPT TO:<address>\r\n".into();
    };
    let (path, params) = match addr::split_args(arg) {
        Ok(x) => x,
        Err(p) => return path_problem(p, "recipient"),
    };
    if let Some((k, _)) = params.first() {
        return format!("555 5.5.4 Parameter not known: {k}\r\n");
    }
    // <postmaster> without a domain (RFC 5321 4.1.1.3) is the machine's own postmaster
    let to = if path.eq_ignore_ascii_case("<postmaster>") {
        Mailbox { local: "postmaster".into(), domain: ctx.settings.domains[0].clone() }
    } else {
        match addr::parse_path(path) {
            Ok(Some(m)) => m,
            Ok(None) => return "501 5.1.3 A recipient is needed\r\n".into(),
            Err(p) => return path_problem(p, "recipient"),
        }
    };
    if to.utf8() && !t.utf8 {
        return "553 5.6.7 A Thai or other non-ASCII address needs SMTPUTF8\r\n".into();
    }
    if t.rcpts.len() >= MAX_RECIPIENTS {
        return "452 4.5.3 Too many recipients\r\n".into();
    }
    match ctx.book.lookup(&to.local, &to.domain_key()) {
        Lookup::Boxes(b) => {
            for x in b {
                if !t.boxes.contains(&x) {
                    t.boxes.push(x);
                }
            }
            t.rcpts.push(to);
            "250 2.1.5 Ok\r\n".into()
        }
        Lookup::NotOurs => {
            (ctx.log)(&format!("{}: relay refused to <{}>", ctx.peer, to.text()));
            "550 5.7.1 Relaying not allowed: this server takes mail for its office only\r\n".into()
        }
        Lookup::NoSuch => "550 5.1.1 No such person here\r\n".into(),
        Lookup::Closed => "550 5.2.1 This mailbox is closed\r\n".into(),
    }
}

enum DataEnd {
    Reply(String),
    /// The other side went away.
    Gone,
    Bare,
}

fn data<C: Conn>(l: &mut Lines<C>, ctx: &Ctx, t: &Txn, helo: Option<&(String, bool)>, tls: bool) -> io::Result<DataEnd> {
    if !ctx.store.room() {
        return Ok(DataEnd::Reply("452 4.3.1 Not enough disk space now, try later\r\n".into()));
    }
    let mut draft = match ctx.store.draft() {
        Ok(d) => d,
        Err(e) => {
            (ctx.log)(&format!("cannot write a message: {e}"));
            return Ok(DataEnd::Reply("451 4.3.0 Cannot keep the message now, try later\r\n".into()));
        }
    };
    let (now, offset) = (ctx.clock)();
    let (name, esmtp) = helo.cloned().unwrap_or_default();
    // RFC 3848's words; UTF8 ones from RFC 6531 3.7.3
    let with = match (t.utf8, esmtp, tls) {
        (true, _, true) => "UTF8SMTPS",
        (true, _, false) => "UTF8SMTP",
        (false, true, true) => "ESMTPS",
        (false, true, false) => "ESMTP",
        (false, false, _) => "SMTP",
    };
    let from = t.from.as_ref().and_then(|f| f.as_ref()).map(Mailbox::text).unwrap_or_default();
    let mut head = format!("Return-Path: <{from}>\r\nReceived: from {name} ({})\r\n\tby {} (Phai Mail) with {with}", ip_text(ctx.peer), ctx.settings.hostname);
    if let [one] = t.rcpts.as_slice() {
        head += &format!("\r\n\tfor <{}>", one.text());
    }
    head += &format!(";\r\n\t{}\r\n", date(now, offset));
    let mut size = head.len() as u64;
    let mut failed = draft.write(head.as_bytes()).err();
    l.send("354 End data with <CR><LF>.<CR><LF>\r\n")?;
    let mut too_big = false;
    let mut too_long = false;
    loop {
        l.io.set_wait(DATA_WAIT);
        let Some((mut line, ending)) = l.line(TEXT_MAX)? else { return Ok(DataEnd::Gone) };
        match ending {
            Ending::TooLong => {
                too_long = true;
                continue;
            }
            Ending::Bare => return Ok(DataEnd::Bare),
            Ending::CrLf => {}
        }
        if line == b"." {
            break;
        }
        if line.first() == Some(&b'.') {
            line.remove(0);
        }
        size += line.len() as u64 + 2;
        if size > ctx.settings.max_size {
            too_big = true;
        }
        if too_big || too_long || failed.is_some() {
            continue;
        }
        line.extend_from_slice(b"\r\n");
        if let Err(e) = draft.write(&line) {
            failed = Some(e);
        }
    }
    let r = if too_big {
        format!("552 5.3.4 Larger than {} bytes\r\n", ctx.settings.max_size)
    } else if too_long {
        format!("554 5.6.0 A line longer than {TEXT_MAX} octets (RFC 5321 4.5.3.1.6)\r\n")
    } else if let Some(e) = failed {
        (ctx.log)(&format!("cannot write a message: {e}"));
        "451 4.3.0 Cannot keep the message now, try later\r\n".into()
    } else {
        match draft.finish(&t.boxes) {
            Ok(id) => {
                let to: Vec<String> = t.rcpts.iter().map(|r| format!("<{}>", r.text())).collect();
                (ctx.log)(&format!("รับ {} <{from}> -> {} {size} ไบต์ {id}", ctx.peer, to.join(" ")));
                format!("250 2.0.0 Ok: kept as {id}\r\n")
            }
            Err(e) => {
                (ctx.log)(&format!("cannot keep a message: {e}"));
                "451 4.3.0 Cannot keep the message now, try later\r\n".into()
            }
        }
    };
    Ok(DataEnd::Reply(r))
}
