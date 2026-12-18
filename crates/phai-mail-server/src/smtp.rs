//! One SMTP connection, the receiving side (RFC 5321; docs/mail.md ม1, ม3). Generic over the
//! stream, so the whole conversation is tested on bytes: commands in, replies out, messages into a
//! [`Store`]. Port 25 takes mail for the office's own domains only (never an open relay).
//! Submission (RFC 6409, ports 587 and 465: [`Ctx::submit`]) takes the office's own people's mail
//! after AUTH (RFC 4954): to the office's boxes, and out of the office when `send-out` is on, sent
//! only as the person or a group they are in.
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
//! - too slow: 5 minutes for a command, 10 for a line of a message, 30 for the whole connection;
//! - a password on a plain line: AUTH only after TLS (or from this machine), 538 before it;
//!   guessing: the guard of phai-ssh ([`Submit::failed`]) shuts the address out.

use crate::addr::{self, Mailbox, Problem};
use crate::book::{Book, Lookup};
use crate::settings::Settings;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// Into every box (logins), and into the queue for `out` (addresses of other domains) when
    /// some; its name back. All or nothing.
    fn finish(self: Box<Self>, boxes: &[String], out: Option<&Outgoing>) -> Result<String, String>;
    /// What was written so far, from its start (to check it before it is kept).
    fn reopen(&self) -> io::Result<Box<dyn Read>> {
        Err(io::Error::other("this store cannot read a draft back"))
    }
    /// Into each box's Junk folder instead of its inbox (DMARC p=quarantine).
    fn junk(&mut self) {}
}

/// SPF, DKIM and DMARC for mail coming in on port 25 (ม5): given the HELO name, the MAIL FROM
/// address and the message from its start.
pub type Judge<'a> = &'a dyn Fn(&str, &str, &mut dyn FnMut() -> io::Result<Box<dyn Read>>) -> crate::auth::Judged;

/// A message's way out of the office (ม3).
pub struct Outgoing {
    pub from: String,
    pub to: Vec<String>,
}

/// What a submission port needs (RFC 6409): who may log in.
pub struct Submit<'a> {
    /// Is this the person's password? (Called for unknown names too, so it takes as long.)
    pub password_ok: &'a dyn Fn(&str, &str) -> bool,
    /// A failed login; true when this address is shut out now.
    pub failed: &'a dyn Fn() -> bool,
    pub logged_in: &'a dyn Fn(),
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
    /// Some: a submission port (587, 465), not port 25.
    pub submit: Option<Submit<'a>>,
    /// Some: mail from outside is checked (port 25, not the office's own programs on loopback).
    pub judge: Option<Judge<'a>>,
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
    /// Addresses of other domains (submission with send-out on).
    out: Vec<String>,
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

/// The conversation on one stream. `tls`: TLS is already on (after STARTTLS: no greeting again).
pub fn serve<C: Conn>(io: C, ctx: &Ctx, tls: bool) -> io::Result<End<C>> {
    run(io, ctx, tls, !tls)
}

/// The conversation on a stream in TLS from its start (port 465, RFC 8314): greeted inside it.
pub fn serve_in_tls<C: Conn>(io: C, ctx: &Ctx) -> io::Result<End<C>> {
    run(io, ctx, true, true)
}

fn run<C: Conn>(io: C, ctx: &Ctx, tls: bool, greet: bool) -> io::Result<End<C>> {
    let started = Instant::now();
    let mut l = Lines { io, buf: Vec::new(), at: 0 };
    let host = ctx.settings.hostname.clone();
    if greet {
        l.send(&format!("220 {host} ESMTP Phai Mail\r\n"))?;
    }
    let mut helo: Option<(String, bool)> = None;
    let mut t = Txn::default();
    let mut bad = 0u32;
    // the person logged in (submission)
    let mut user: Option<String> = None;
    let auth_ok = ctx.submit.is_some() && (tls || local(ctx.peer));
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
                                    if auth_ok && user.is_none() {
                                        r += "250-AUTH PLAIN LOGIN\r\n";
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
                        "AUTH" => match (&ctx.submit, &helo) {
                            (None, _) => "502 5.5.1 AUTH is on the submission ports (587, 465)\r\n".into(),
                            (_, None) => "503 5.5.1 EHLO first\r\n".into(),
                            (Some(_), _) if user.is_some() => "503 5.5.1 Already logged in\r\n".into(),
                            (Some(_), _) if t.from.is_some() => "503 5.5.1 Not during a mail (RSET first)\r\n".into(),
                            (Some(_), _) if !auth_ok => "538 5.7.11 Start TLS first (STARTTLS, or port 465)\r\n".into(),
                            (Some(sub), _) => match auth(&mut l, ctx, sub, arg)? {
                                Auth::In(login) => {
                                    user = Some(login);
                                    "235 2.7.0 Logged in\r\n".into()
                                }
                                Auth::Reply(r) => r,
                                Auth::ShutOut => {
                                    l.send("421 4.7.0 Too many failed logins from your address, try later\r\n")?;
                                    return Ok(End::Closed);
                                }
                                Auth::Gone => return Ok(End::Closed),
                            },
                        },
                        "MAIL" => match (&helo, &t.from) {
                            (None, _) => "503 5.5.1 EHLO or HELO first\r\n".into(),
                            (_, Some(_)) => "503 5.5.1 MAIL already given (RSET first)\r\n".into(),
                            _ if ctx.submit.is_some() && user.is_none() => "530 5.7.0 Log in first (AUTH)\r\n".into(),
                            _ => mail(arg, ctx, &mut t, helo.as_ref().is_some_and(|h| h.1), user.as_deref()),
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
                            } else if t.boxes.is_empty() && t.out.is_empty() {
                                "554 5.5.1 No valid recipients\r\n".into()
                            } else {
                                match data(&mut l, ctx, &t, helo.as_ref(), tls, user.as_deref())? {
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
                        "HELP" => "214 2.0.0 Phai Mail: EHLO AUTH MAIL RCPT DATA RSET NOOP QUIT STARTTLS\r\n".into(),
                        "QUIT" => {
                            l.send(&format!("221 2.0.0 {host} Bye\r\n"))?;
                            return Ok(End::Quit);
                        }
                        _ => "500 5.5.2 Unknown command\r\n".into(),
                    }
                }
            },
        };
        if reply.starts_with("50") || reply.starts_with("530") {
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

fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_loopback(),
        IpAddr::V6(a) => a.is_loopback() || a.to_ipv4_mapped().is_some_and(|v| v.is_loopback()),
    }
}

enum Auth {
    In(String),
    Reply(String),
    ShutOut,
    Gone,
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s == "=" {
        return Some(Vec::new());
    }
    if s.is_empty() || !s.len().is_multiple_of(4) || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=') {
        return None;
    }
    Some(crate::mime::base64(s.as_bytes()))
}

/// RFC 4954 AUTH with PLAIN (RFC 4616) or LOGIN (the older form many mail programs still use).
fn auth<C: Conn>(l: &mut Lines<C>, ctx: &Ctx, sub: &Submit, arg: &str) -> io::Result<Auth> {
    let mut w = arg.split_whitespace();
    let mech = w.next().unwrap_or("").to_ascii_uppercase();
    let initial = w.next().map(str::to_string);
    let ask = |l: &mut Lines<C>, prompt: &str| -> io::Result<Option<String>> {
        l.send(&format!("334 {prompt}\r\n"))?;
        match l.line(COMMAND_MAX)? {
            Some((b, Ending::CrLf)) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
            Some(_) => Ok(Some("*".into())),
            None => Ok(None),
        }
    };
    let (name, pass) = match mech.as_str() {
        "PLAIN" => {
            let resp = match initial {
                Some(i) => i,
                None => match ask(l, "")? {
                    Some(r) => r,
                    None => return Ok(Auth::Gone),
                },
            };
            if resp.trim() == "*" {
                return Ok(Auth::Reply("501 5.7.0 Cancelled\r\n".into()));
            }
            let Some(raw) = base64(&resp) else { return Ok(Auth::Reply("501 5.5.2 Not base64\r\n".into())) };
            let parts: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
            if parts.len() != 3 {
                return Ok(Auth::Reply("501 5.5.2 PLAIN is authzid NUL name NUL password\r\n".into()));
            }
            let (z, n, p) = (String::from_utf8_lossy(parts[0]).into_owned(), String::from_utf8_lossy(parts[1]).into_owned(), String::from_utf8_lossy(parts[2]).into_owned());
            if !z.is_empty() && z != n {
                return Ok(Auth::Reply("535 5.7.8 One may act only as oneself\r\n".into()));
            }
            (n, p)
        }
        "LOGIN" => {
            let n = match initial {
                Some(i) => i,
                None => match ask(l, "VXNlcm5hbWU6")? {
                    Some(r) => r,
                    None => return Ok(Auth::Gone),
                },
            };
            if n.trim() == "*" {
                return Ok(Auth::Reply("501 5.7.0 Cancelled\r\n".into()));
            }
            let p = match ask(l, "UGFzc3dvcmQ6")? {
                Some(r) => r,
                None => return Ok(Auth::Gone),
            };
            if p.trim() == "*" {
                return Ok(Auth::Reply("501 5.7.0 Cancelled\r\n".into()));
            }
            match (base64(&n), base64(&p)) {
                (Some(n), Some(p)) => (String::from_utf8_lossy(&n).into_owned(), String::from_utf8_lossy(&p).into_owned()),
                _ => return Ok(Auth::Reply("501 5.5.2 Not base64\r\n".into())),
            }
        }
        _ => return Ok(Auth::Reply("504 5.5.4 PLAIN or LOGIN\r\n".into())),
    };
    let mut login = name.trim().to_lowercase();
    if let Some((lp, d)) = login.clone().rsplit_once('@') {
        if ctx.book.ours(&d.trim_end_matches('.').to_ascii_lowercase()) {
            login = lp.to_string();
        }
    }
    let known = ctx.book.people.get(&login) == Some(&true) && !login.starts_with('.') && !login.contains(['/', '\\', '\0']);
    let pw = (sub.password_ok)(if known { &login } else { "" }, &pass);
    if known && pw {
        (sub.logged_in)();
        (ctx.log)(&format!("{}: submission {login} logged in", ctx.peer));
        return Ok(Auth::In(login));
    }
    (ctx.log)(&format!("{}: submission login refused for {:?}", ctx.peer, name.chars().take(64).collect::<String>()));
    if (sub.failed)() {
        return Ok(Auth::ShutOut);
    }
    Ok(Auth::Reply("535 5.7.8 Wrong name or password\r\n".into()))
}

/// May `user` send as `from`? Their own address, or a group they are in, at the office's domains.
fn may_send_as(ctx: &Ctx, user: &str, from: &Mailbox) -> bool {
    if !ctx.book.ours(&from.domain_key()) {
        return false;
    }
    let local = from.local.to_lowercase();
    local == user || ctx.book.groups.get(&local).is_some_and(|m| m.iter().any(|x| x == user))
}

fn mail(arg: &str, ctx: &Ctx, t: &mut Txn, esmtp: bool, user: Option<&str>) -> String {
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
    if let Some(user) = user {
        match &from {
            Some(f) if may_send_as(ctx, user, f) => {}
            _ => {
                (ctx.log)(&format!("{}: {user} may not send as <{}>", ctx.peer, from.as_ref().map(Mailbox::text).unwrap_or_default()));
                return format!("553 5.7.1 You may send as yourself ({user}@{}) or a group you are in\r\n", ctx.settings.domains[0]);
            }
        }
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
    if t.rcpts.len() + t.out.len() >= MAX_RECIPIENTS {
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
        Lookup::NotOurs if ctx.submit.is_some() => {
            if !ctx.settings.send_out {
                return "550 5.7.1 Sending out of the office is turned off here (send-out = no)\r\n".into();
            }
            let a = to.text();
            if !t.out.contains(&a) {
                t.out.push(a);
            }
            "250 2.1.5 Ok, it will be sent out\r\n".into()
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

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Is this a header line naming `field` (any case)?
fn names(line: &[u8], field: &str) -> bool {
    line.len() > field.len() && line[field.len()] == b':' && line[..field.len()].eq_ignore_ascii_case(field.as_bytes())
}

fn data<C: Conn>(l: &mut Lines<C>, ctx: &Ctx, t: &Txn, helo: Option<&(String, bool)>, tls: bool, user: Option<&str>) -> io::Result<DataEnd> {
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
    // logged in: RFC 3848's A (ESMTPSA), RFC 6531's UTF8SMTPSA
    let with = if user.is_some() && with != "SMTP" { format!("{with}A") } else { with.to_string() };
    // submission adds a Date and a Message-ID the program left out (RFC 6409 8.2, 8.3)
    let mut in_head = user.is_some();
    let (mut has_date, mut has_id) = (false, false);
    let missing = |has_date: bool, has_id: bool| -> String {
        let mut m = String::new();
        if !has_date {
            m += &format!("Date: {}\r\n", date(now, offset));
        }
        if !has_id {
            m += &format!("Message-ID: <{now}.{}.{}@{}>\r\n", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst), ctx.settings.hostname);
        }
        m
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
        if in_head {
            if line.is_empty() {
                in_head = false;
                let m = missing(has_date, has_id);
                size += m.len() as u64;
                if failed.is_none() {
                    failed = draft.write(m.as_bytes()).err();
                }
            } else {
                has_date |= names(&line, "Date");
                has_id |= names(&line, "Message-ID");
            }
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
    if in_head && failed.is_none() && !too_big && !too_long {
        // a message of header lines alone
        failed = draft.write(missing(has_date, has_id).as_bytes()).err();
    }
    let r = if too_big {
        format!("552 5.3.4 Larger than {} bytes\r\n", ctx.settings.max_size)
    } else if too_long {
        format!("554 5.6.0 A line longer than {TEXT_MAX} octets (RFC 5321 4.5.3.1.6)\r\n")
    } else if let Some(e) = failed {
        (ctx.log)(&format!("cannot write a message: {e}"));
        "451 4.3.0 Cannot keep the message now, try later\r\n".into()
    } else {
        let out = (!t.out.is_empty()).then(|| Outgoing { from: from.clone(), to: t.out.clone() });
        let mut refused = None;
        if let (None, Some(judge)) = (user, ctx.judge) {
            let j = judge(&name, &from, &mut || draft.reopen());
            (ctx.log)(&format!("ตรวจ {} <{from}>: {}", ctx.peer, j.summary));
            match &j.action {
                crate::auth::Action::Reject(r) => refused = Some(r.clone()),
                _ => {
                    // the results on top: a second draft, the first dropped (and removed)
                    let again = draft.reopen().map_err(|e| e.to_string()).and_then(|r| {
                        let mut d2 = ctx.store.draft()?;
                        crate::auth::rewrite(r, &j.header, &ctx.settings.hostname, &mut |b| d2.write(b)).map_err(|e| e.to_string())?;
                        Ok(d2)
                    });
                    match again {
                        Ok(d2) => draft = d2,
                        Err(e) => (ctx.log)(&format!("Authentication-Results not added: {e}")),
                    }
                    if j.action == crate::auth::Action::Junk {
                        draft.junk();
                    }
                }
            }
        }
        if let Some(r) = refused {
            return Ok(DataEnd::Reply(r));
        }
        match draft.finish(&t.boxes, out.as_ref()) {
            Ok(id) => {
                let to: Vec<String> = t.rcpts.iter().map(|r| format!("<{}>", r.text())).chain(t.out.iter().map(|a| format!("<{a}> (ส่งออก)"))).collect();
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
