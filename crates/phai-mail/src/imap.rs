//! One IMAP connection (docs/mail.md ม2): IMAP4rev1 (RFC 3501) and IMAP4rev2 (RFC 9051) on the
//! same session, rev1's answers until the client says `ENABLE IMAP4rev2`. Generic over the
//! stream, so the whole of it is tested on bytes.
//!
//! What could go wrong, and what is done:
//! - a password on a plain line: LOGINDISABLED before TLS, except from this machine itself;
//! - guessing: [`Ctx::failed`] (phai-ssh's guard) shuts an address out; a wrong name takes as
//!   long as a wrong password (the caller's [`Ctx::password_ok`]);
//! - a command or literal too long: 64 KiB, APPEND up to the message size, and every APPEND in
//!   flight together under [`APPEND_BUDGET`]; a synchronizing literal too big is refused before
//!   it is sent, a non-synchronizing one is read and thrown away;
//! - another connection of the same person changing the folder: each answer works on UIDs; an
//!   expunge is told only where RFC 9051 7.5.1 allows (never during FETCH, STORE or SEARCH), and
//!   until then the message is kept in this connection's numbering;
//! - many messages: FETCH writes each message's answer as it goes, nothing is quadratic;
//! - waiting: 60 s before login, 30 minutes after (RFC 9051 5.4), IDLE as long.

use crate::book::Book;
use crate::imapwire::{self as w, Args, Item, Key, Section};
use crate::mailbox::{self as mb, Folder, Locks, Msg};
use crate::mime;
use crate::settings::Settings;
use crate::smtp::Conn;
use std::collections::HashSet;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const LINE_MAX: usize = 64 << 10;
pub const LITERAL_MAX: usize = 64 << 10;
pub const APPEND_BUDGET: u64 = 512 << 20;
pub const MAX_BAD: u32 = 20;
pub const BEFORE_LOGIN: Duration = Duration::from_secs(60);
pub const AFTER_LOGIN: Duration = Duration::from_secs(30 * 60);
/// How often IDLE looks at the folder.
pub const IDLE_LOOK: Duration = Duration::from_secs(2);

pub struct Ctx<'a> {
    pub settings: &'a Settings,
    pub book: &'a Book,
    pub peer: IpAddr,
    pub tls_ready: bool,
    /// Where the boxes are (`/var/lib/phai-mail`).
    pub boxes: &'a Path,
    pub locks: &'a Locks,
    /// Seconds since 1970 and the local offset.
    pub clock: &'a dyn Fn() -> (i64, i32),
    /// Is this the person's password? (Called for unknown names too, so it takes as long.)
    pub password_ok: &'a dyn Fn(&str, &str) -> bool,
    /// A failed login; true when this address is shut out now.
    pub failed: &'a dyn Fn() -> bool,
    /// A login succeeded (the connection no longer counts as waiting).
    pub logged_in: &'a dyn Fn(),
    pub append_bytes: &'a AtomicU64,
    pub log: &'a dyn Fn(&str),
}

pub enum End<C> {
    Logout,
    Closed,
    StartTls(C),
}

// ------------------------------------------------------------------ reading

struct Reader<C> {
    io: C,
    buf: Vec<u8>,
    at: usize,
}

enum Got {
    Cmd(Vec<u8>),
    /// A literal larger than allowed (its tag).
    TooBig(String),
    TooLong,
    Eof,
}

impl<C: Conn> Reader<C> {
    fn fill(&mut self) -> io::Result<bool> {
        if self.at > 0 && self.at == self.buf.len() {
            self.buf.clear();
            self.at = 0;
        } else if self.at > 1 << 20 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        let mut chunk = [0u8; 16384];
        let n = self.io.read(&mut chunk)?;
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    }

    /// A line with its CRLF, taken only when whole (a timeout leaves the buffer as it was).
    fn line(&mut self, max: usize) -> io::Result<Option<Result<Vec<u8>, ()>>> {
        loop {
            if let Some(p) = self.buf[self.at..].iter().position(|&b| b == b'\n') {
                let l = self.buf[self.at..self.at + p + 1].to_vec();
                self.at += p + 1;
                return Ok(Some(if l.len() > max { Err(()) } else { Ok(l) }));
            }
            if self.buf.len() - self.at > max {
                // too long: thrown away up to its end
                loop {
                    self.at = self.buf.len();
                    if !self.fill()? {
                        return Ok(None);
                    }
                    if let Some(p) = self.buf[self.at..].iter().position(|&b| b == b'\n') {
                        self.at += p + 1;
                        return Ok(Some(Err(())));
                    }
                }
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    fn exact(&mut self, n: usize, keep: bool) -> io::Result<Option<Vec<u8>>> {
        let mut out = Vec::new();
        let mut left = n;
        while left > 0 {
            if self.at >= self.buf.len() && !self.fill()? {
                return Ok(None);
            }
            let take = left.min(self.buf.len() - self.at);
            if keep {
                out.extend_from_slice(&self.buf[self.at..self.at + take]);
            }
            self.at += take;
            left -= take;
        }
        Ok(Some(out))
    }

    fn send(&mut self, b: &[u8]) -> io::Result<()> {
        self.io.write_all(b)?;
        self.io.flush()
    }

    /// A whole command, its literals read in (the client told "+" for each synchronizing one).
    fn command(&mut self, append_max: usize, budget: &AtomicU64, held: &mut u64) -> io::Result<Got> {
        let mut cmd = Vec::new();
        loop {
            let Some(l) = self.line(LINE_MAX)? else { return Ok(Got::Eof) };
            let Ok(l) = l else { return Ok(Got::TooLong) };
            cmd.extend_from_slice(&l);
            if cmd.len() > LINE_MAX * 4 + *held as usize {
                return Ok(Got::TooLong);
            }
            let body = l.strip_suffix(b"\r\n").or_else(|| l.strip_suffix(b"\n")).unwrap_or(&l);
            let Some(open) = body.iter().rposition(|&b| b == b'{').filter(|_| body.ends_with(b"}")) else {
                return Ok(Got::Cmd(cmd));
            };
            let inner = &body[open + 1..body.len() - 1];
            let (digits, sync) = match inner.last() {
                Some(b'+') | Some(b'-') => (&inner[..inner.len() - 1], false),
                _ => (inner, true),
            };
            let Some(n) = std::str::from_utf8(digits).ok().and_then(|d| d.parse::<usize>().ok()) else {
                return Ok(Got::Cmd(cmd));
            };
            let tag = String::from_utf8_lossy(cmd.split(|&b| b == b' ').next().unwrap_or(b"*")).into_owned();
            let is_append = cmd.split(|&b| b == b' ').nth(1).is_some_and(|v| v.eq_ignore_ascii_case(b"APPEND"));
            let max = if is_append { append_max } else { LITERAL_MAX };
            let big = n > LITERAL_MAX;
            let over_budget = big && budget.load(Ordering::SeqCst) + n as u64 > APPEND_BUDGET;
            if n > max || over_budget {
                if !sync {
                    // already on its way: read and thrown away
                    if self.exact(n, false)?.is_none() {
                        return Ok(Got::Eof);
                    }
                    let _ = self.line(LINE_MAX)?;
                }
                return Ok(Got::TooBig(tag));
            }
            if big {
                budget.fetch_add(n as u64, Ordering::SeqCst);
                *held += n as u64;
            }
            if sync {
                self.send(b"+ Ready\r\n")?;
            }
            let Some(lit) = self.exact(n, true)? else { return Ok(Got::Eof) };
            cmd.extend_from_slice(&lit);
        }
    }
}

// ------------------------------------------------------------------ the session

struct Selected {
    name: String,
    folder: Folder,
    read_only: bool,
    /// UIDs in message-number order, as this connection was last told.
    view: Vec<u32>,
    /// Their flags as last told.
    told: Vec<(u8, u32)>,
}

struct Session<'c, 'a, C> {
    r: Reader<C>,
    ctx: &'c Ctx<'a>,
    tls: bool,
    user: Option<(String, PathBuf, Arc<Mutex<()>>)>,
    rev2: bool,
    utf8: bool,
    sel: Option<Selected>,
    bad: u32,
}

fn lower_has(hay: &str, needle: &str) -> bool {
    needle.is_empty() || hay.to_lowercase().contains(&needle.to_lowercase())
}

pub fn serve<C: Conn>(io: C, ctx: &Ctx, tls: bool, greeted: bool) -> io::Result<End<C>> {
    let mut s = Session { r: Reader { io, buf: Vec::new(), at: 0 }, ctx, tls, user: None, rev2: false, utf8: false, sel: None, bad: 0 };
    if !greeted {
        let g = format!("* OK [CAPABILITY {}] Phai Mail ready\r\n", s.caps());
        s.r.send(g.as_bytes())?;
    }
    let mut held = 0u64;
    loop {
        if held > 0 {
            ctx.append_bytes.fetch_sub(held, Ordering::SeqCst);
            held = 0;
        }
        s.r.io.set_wait(if s.user.is_some() { AFTER_LOGIN } else { BEFORE_LOGIN });
        let got = match s.r.command(ctx.settings.max_size as usize, ctx.append_bytes, &mut held) {
            Ok(g) => g,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                let _ = s.r.send(b"* BYE Too long without a command\r\n");
                return Ok(End::Closed);
            }
            Err(e) => return Err(e),
        };
        let cmd = match got {
            Got::Eof => return Ok(End::Closed),
            Got::TooLong => {
                s.r.send(b"* BAD Command line too long\r\n")?;
                if s.bad_one() {
                    return Ok(End::Closed);
                }
                continue;
            }
            Got::TooBig(tag) => {
                s.r.send(format!("{tag} NO [TOOBIG] Larger than allowed ({} bytes for a message), or the server is busy\r\n", ctx.settings.max_size).as_bytes())?;
                continue;
            }
            Got::Cmd(c) => c,
        };
        let body = cmd.strip_suffix(b"\r\n").or_else(|| cmd.strip_suffix(b"\n")).unwrap_or(&cmd);
        let mut a = Args::new(body);
        let tag = String::from_utf8_lossy(a_tag(&mut a)).into_owned();
        if tag.is_empty() || a.sp().is_err() {
            s.r.send(b"* BAD A tag and a command are needed\r\n")?;
            if s.bad_one() {
                return Ok(End::Closed);
            }
            continue;
        }
        let verb = a.atom().unwrap_or_default().to_ascii_uppercase();
        match s.run(&tag, &verb, &mut a) {
            Ok(Flow::Go) => {}
            Ok(Flow::Logout) => return Ok(End::Logout),
            Ok(Flow::Close) => return Ok(End::Closed),
            Ok(Flow::StartTls) => {
                if s.r.at < s.r.buf.len() {
                    (ctx.log)(&format!("{}: bytes after STARTTLS before TLS: closed", ctx.peer));
                    return Ok(End::Closed);
                }
                return Ok(End::StartTls(s.r.io));
            }
            Err(Fail::Bad(m)) => {
                s.r.send(format!("{tag} BAD {m}\r\n").as_bytes())?;
                if s.bad_one() {
                    return Ok(End::Closed);
                }
            }
            Err(Fail::No(m)) => s.r.send(format!("{tag} NO {m}\r\n").as_bytes())?,
            Err(Fail::Io(e)) => return Err(e),
        }
    }
}

fn a_tag<'b>(a: &mut Args<'b>) -> &'b [u8] {
    let rest = a.rest();
    let n = rest.iter().take_while(|&&c| c > 0x20 && c < 0x7f && !matches!(c, b'(' | b')' | b'{' | b'%' | b'*' | b'"' | b'\\' | b'+')).count();
    a.at += n;
    &rest[..n]
}

enum Flow {
    Go,
    Logout,
    Close,
    StartTls,
}

enum Fail {
    Bad(String),
    No(String),
    Io(io::Error),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Bad(s)
    }
}
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        Fail::Io(e)
    }
}

type Res = Result<Flow, Fail>;

fn no(e: impl std::fmt::Display) -> Fail {
    Fail::No(e.to_string())
}

impl<C: Conn> Session<'_, '_, C> {
    fn bad_one(&mut self) -> bool {
        self.bad += 1;
        if self.bad >= MAX_BAD {
            let _ = self.r.send(b"* BYE Too many wrong commands\r\n");
            return true;
        }
        false
    }

    fn login_allowed(&self) -> bool {
        let local = match self.ctx.peer {
            IpAddr::V4(a) => a.is_loopback(),
            IpAddr::V6(a) => a.is_loopback() || a.to_ipv4_mapped().is_some_and(|v| v.is_loopback()),
        };
        self.tls || local
    }

    fn caps(&self) -> String {
        let mut c = String::from("IMAP4rev1 IMAP4rev2 LITERAL+ SASL-IR ID ENABLE IDLE");
        if self.user.is_none() {
            if self.ctx.tls_ready && !self.tls {
                c += " STARTTLS";
            }
            c += if self.login_allowed() { " AUTH=PLAIN" } else { " LOGINDISABLED" };
        } else {
            c += &format!(" NAMESPACE UIDPLUS MOVE UNSELECT CHILDREN SPECIAL-USE LIST-EXTENDED LIST-STATUS ESEARCH STATUS=SIZE BINARY UTF8=ACCEPT APPENDLIMIT={}", self.ctx.settings.max_size);
        }
        c
    }

    fn send(&mut self, s: &str) -> io::Result<()> {
        self.r.send(s.as_bytes())
    }

    fn name_in(&self, raw: &[u8]) -> Result<String, Fail> {
        let s = String::from_utf8(raw.to_vec()).map_err(|_| Fail::Bad("a folder's name is UTF-8".into()))?;
        let s = if self.utf8 { s } else { w::utf7_decode(&s).unwrap_or(s) };
        Ok(mb::canonical(&s))
    }

    fn name_out(&self, out: &mut Vec<u8>, name: &str) {
        let n = if self.utf8 { name.to_string() } else { w::utf7_encode(name) };
        w::string(out, n.as_bytes(), self.utf8);
    }

    fn root(&self) -> Result<(PathBuf, Arc<Mutex<()>>), Fail> {
        match &self.user {
            Some((_, r, l)) => Ok((r.clone(), l.clone())),
            None => Err(Fail::Bad("Log in first".into())),
        }
    }

    fn need_selected(&self) -> Result<(), Fail> {
        if self.sel.is_none() {
            return Err(Fail::Bad("Select a folder first".into()));
        }
        Ok(())
    }

    fn run(&mut self, tag: &str, verb: &str, a: &mut Args) -> Res {
        match verb {
            "CAPABILITY" => {
                a.end()?;
                let c = format!("* CAPABILITY {}\r\n{tag} OK CAPABILITY completed\r\n", self.caps());
                self.send(&c)?;
            }
            "NOOP" | "CHECK" => {
                a.end()?;
                if verb == "CHECK" {
                    self.need_selected()?;
                }
                self.updates(true)?;
                self.send(&format!("{tag} OK {verb} completed\r\n"))?;
            }
            "LOGOUT" => {
                self.send(&format!("* BYE Phai Mail logging out\r\n{tag} OK LOGOUT completed\r\n"))?;
                return Ok(Flow::Logout);
            }
            "ID" => {
                a.sp()?;
                let v = env!("CARGO_PKG_VERSION");
                self.send(&format!("* ID (\"name\" \"Phai Mail\" \"vendor\" \"Phai\" \"version\" \"{v}\")\r\n{tag} OK ID completed\r\n"))?;
            }
            "STARTTLS" => {
                a.end()?;
                if self.tls || self.user.is_some() {
                    return Err(Fail::Bad("TLS is already on, or logged in".into()));
                }
                if !self.ctx.tls_ready {
                    return Err(Fail::No("TLS is not available now".into()));
                }
                self.send(&format!("{tag} OK Begin TLS now\r\n"))?;
                return Ok(Flow::StartTls);
            }
            "LOGIN" => {
                if self.user.is_some() {
                    return Err(Fail::Bad("Already logged in".into()));
                }
                a.sp()?;
                let name = a.astring_text()?;
                a.sp()?;
                let pass = a.astring_text()?;
                a.end()?;
                return self.login(tag, &name, &pass);
            }
            "AUTHENTICATE" => {
                if self.user.is_some() {
                    return Err(Fail::Bad("Already logged in".into()));
                }
                a.sp()?;
                let mech = a.atom()?;
                if !mech.eq_ignore_ascii_case("PLAIN") {
                    return Err(Fail::No("Only PLAIN is offered".into()));
                }
                let initial = if a.more() { Some(a.atom().or_else(|_| a.astring_text())?) } else { None };
                a.end()?;
                let resp = match initial {
                    Some(i) => i,
                    None => {
                        self.send("+ \r\n")?;
                        match self.r.line(LINE_MAX)? {
                            Some(Ok(l)) => String::from_utf8_lossy(&l).trim_end().to_string(),
                            _ => return Ok(Flow::Close),
                        }
                    }
                };
                if resp == "*" {
                    return Err(Fail::Bad("Authentication cancelled".into()));
                }
                let raw = if resp == "=" { Vec::new() } else { mime::base64(resp.as_bytes()) };
                let parts: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
                if parts.len() != 3 {
                    return Err(Fail::Bad("PLAIN is authzid NUL name NUL password (RFC 4616)".into()));
                }
                let (authz, name, pass) = (String::from_utf8_lossy(parts[0]), String::from_utf8_lossy(parts[1]), String::from_utf8_lossy(parts[2]));
                if !authz.is_empty() && authz != name {
                    return Err(Fail::No("[AUTHORIZATIONFAILED] One may act only as oneself".into()));
                }
                return self.login(tag, &name, &pass);
            }
            "ENABLE" => {
                self.root()?;
                let mut on = Vec::new();
                while a.more() {
                    let c = a.atom()?.to_ascii_uppercase();
                    match c.as_str() {
                        "IMAP4REV2" if !self.rev2 => {
                            self.rev2 = true;
                            on.push("IMAP4rev2");
                        }
                        "UTF8=ACCEPT" if !self.utf8 => {
                            self.utf8 = true;
                            on.push("UTF8=ACCEPT");
                        }
                        _ => {}
                    }
                }
                self.send(&format!("* ENABLED{}{}\r\n{tag} OK ENABLE completed\r\n", if on.is_empty() { "" } else { " " }, on.join(" ")))?;
            }
            "SELECT" | "EXAMINE" => {
                let (root, lock) = self.root()?;
                a.sp()?;
                let name = self.name_in(&a.astring()?)?;
                // (CONDSTORE) and others are read and not used
                let _ = a.more();
                let was = self.sel.take().is_some();
                if was && self.rev2 {
                    self.send("* OK [CLOSED] Previous folder closed\r\n")?;
                }
                let dir = mb::dir_of(&root, &name).map_err(no)?;
                let folder = {
                    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    Folder::open(&dir).map_err(|_| Fail::No("[NONEXISTENT] No such folder".into()))?
                };
                let view: Vec<u32> = folder.msgs.iter().map(|m| m.uid).collect();
                let told: Vec<(u8, u32)> = folder.msgs.iter().map(|m| (m.flags, m.kw)).collect();
                let kws: String = folder.keywords.iter().map(|k| format!(" {k}")).collect();
                let ro = verb == "EXAMINE";
                let mut o = format!("* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft{kws})\r\n");
                o += &if ro { "* OK [PERMANENTFLAGS ()] Read-only\r\n".to_string() } else { format!("* OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft{kws} \\*)] Flags kept\r\n") };
                o += &format!("* {} EXISTS\r\n", view.len());
                if !self.rev2 {
                    o += "* 0 RECENT\r\n";
                    if let Some(i) = folder.msgs.iter().position(|m| m.flags & mb::SEEN == 0) {
                        o += &format!("* OK [UNSEEN {}] First unseen\r\n", i + 1);
                    }
                }
                o += &format!("* OK [UIDVALIDITY {}] UIDs valid\r\n* OK [UIDNEXT {}] Predicted next UID\r\n", folder.validity, folder.next);
                let mut ob = o.into_bytes();
                if self.rev2 {
                    ob.extend_from_slice(b"* LIST () \"/\" ");
                    self.name_out(&mut ob, &name);
                    ob.extend_from_slice(b"\r\n");
                }
                ob.extend_from_slice(format!("{tag} OK [{}] {verb} completed\r\n", if ro { "READ-ONLY" } else { "READ-WRITE" }).as_bytes());
                self.r.send(&ob)?;
                self.sel = Some(Selected { name, folder, read_only: ro, view, told });
            }
            "CREATE" | "DELETE" | "SUBSCRIBE" | "UNSUBSCRIBE" => {
                let (root, lock) = self.root()?;
                a.sp()?;
                let name = self.name_in(&a.astring()?)?;
                a.end()?;
                {
                    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    match verb {
                        "CREATE" => mb::create(&root, &name).map_err(no)?,
                        "DELETE" => {
                            if self.sel.as_ref().is_some_and(|s| s.name == name) {
                                self.sel = None;
                            }
                            mb::delete(&root, &name).map_err(no)?
                        }
                        "SUBSCRIBE" => mb::subscribe(&root, &name).map_err(no)?,
                        _ => mb::unsubscribe(&root, &name).map_err(no)?,
                    }
                }
                self.updates(true)?;
                self.send(&format!("{tag} OK {verb} completed\r\n"))?;
            }
            "RENAME" => {
                let (root, lock) = self.root()?;
                a.sp()?;
                let from = self.name_in(&a.astring()?)?;
                a.sp()?;
                let to = self.name_in(&a.astring()?)?;
                a.end()?;
                {
                    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    mb::rename(&root, &from, &to, &self.ctx.settings.hostname).map_err(no)?;
                }
                if self.sel.as_ref().is_some_and(|s| s.name == from && from != "INBOX") {
                    self.sel = None;
                }
                self.send(&format!("{tag} OK RENAME completed\r\n"))?;
            }
            "LIST" | "LSUB" => return self.list(tag, verb, a),
            "NAMESPACE" => {
                self.root()?;
                a.end()?;
                self.send(&format!("* NAMESPACE ((\"\" \"/\")) NIL NIL\r\n{tag} OK NAMESPACE completed\r\n"))?;
            }
            "STATUS" => {
                let (root, lock) = self.root()?;
                a.sp()?;
                let name = self.name_in(&a.astring()?)?;
                a.sp()?;
                a.eat(b'(')?;
                let mut items = Vec::new();
                while a.peek() != Some(b')') {
                    if !items.is_empty() {
                        a.sp()?;
                    }
                    items.push(a.atom()?.to_ascii_uppercase());
                    if items.len() > 20 {
                        return Err(Fail::Bad("too many STATUS items".into()));
                    }
                }
                a.at += 1;
                a.end()?;
                let line = self.status_line(&root, &lock, &name, &items)?;
                let mut o = line;
                o.extend_from_slice(format!("{tag} OK STATUS completed\r\n").as_bytes());
                self.r.send(&o)?;
            }
            "APPEND" => return self.append(tag, a),
            "IDLE" => {
                a.end()?;
                self.root()?;
                return self.idle(tag);
            }
            "CLOSE" | "UNSELECT" => {
                a.end()?;
                self.need_selected()?;
                let s = self.sel.take().expect("selected");
                if verb == "CLOSE" && !s.read_only {
                    let (_, lock) = self.root()?;
                    let mut f = s.folder;
                    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    f.sync(true)?;
                    let del: Vec<u32> = f.msgs.iter().filter(|m| m.flags & mb::DELETED != 0).map(|m| m.uid).collect();
                    f.remove(&del)?;
                }
                self.send(&format!("{tag} OK {verb} completed\r\n"))?;
            }
            "EXPUNGE" => {
                a.end()?;
                return self.expunge(tag, None);
            }
            "SEARCH" => return self.search(tag, a, false),
            "FETCH" => return self.fetch(tag, a, false),
            "STORE" => return self.store(tag, a, false),
            "COPY" | "MOVE" => return self.copy(tag, a, false, verb == "MOVE"),
            "UID" => {
                a.sp()?;
                let v = a.atom()?.to_ascii_uppercase();
                return match v.as_str() {
                    "FETCH" => self.fetch(tag, a, true),
                    "STORE" => self.store(tag, a, true),
                    "SEARCH" => self.search(tag, a, true),
                    "COPY" | "MOVE" => self.copy(tag, a, true, v == "MOVE"),
                    "EXPUNGE" => {
                        a.sp()?;
                        let set = a.seq_set()?;
                        a.end()?;
                        self.expunge(tag, Some(set))
                    }
                    _ => Err(Fail::Bad(format!("UID {v} is not a command"))),
                };
            }
            "" => return Err(Fail::Bad("A command is needed".into())),
            _ => return Err(Fail::Bad(format!("Unknown command {verb}"))),
        }
        Ok(Flow::Go)
    }

    fn login(&mut self, tag: &str, name: &str, pass: &str) -> Res {
        if !self.login_allowed() {
            return Err(Fail::No("[PRIVACYREQUIRED] Start TLS first (STARTTLS, or port 993)".into()));
        }
        let mut login = name.trim().to_lowercase();
        if let Some((l, d)) = login.clone().rsplit_once('@') {
            if self.ctx.book.ours(&d.trim_end_matches('.').to_ascii_lowercase()) {
                login = l.to_string();
            }
        }
        let good_name = self.ctx.book.people.get(&login) == Some(&true) && !login.contains(['/', '\\', '\0']) && !login.starts_with('.');
        // always checked: an unknown name takes as long as a known one
        let pw = (self.ctx.password_ok)(if good_name { &login } else { "" }, pass);
        if !(good_name && pw) {
            (self.ctx.log)(&format!("{}: IMAP login refused for {:?}", self.ctx.peer, name.chars().take(64).collect::<String>()));
            if (self.ctx.failed)() {
                self.send("* BYE Too many failed logins from your address, try later\r\n")?;
                return Ok(Flow::Close);
            }
            return Err(Fail::No("[AUTHENTICATIONFAILED] Wrong name or password".into()));
        }
        let root = self.ctx.boxes.join(&login);
        let lock = self.ctx.locks.of(&login);
        {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            mb::prepare(&root).map_err(|e| Fail::No(format!("[SERVERBUG] The box cannot be made: {e}")))?;
        }
        (self.ctx.logged_in)();
        (self.ctx.log)(&format!("{}: IMAP {login} logged in", self.ctx.peer));
        self.user = Some((login, root, lock));
        let c = format!("{tag} OK [CAPABILITY {}] Logged in\r\n", self.caps());
        self.send(&c)?;
        Ok(Flow::Go)
    }

    /// What changed in the selected folder since this connection was last told: new messages
    /// (EXISTS), flags another changed (FETCH), and, when `expunges`, messages gone (EXPUNGE).
    fn updates(&mut self, expunges: bool) -> io::Result<()> {
        let Some((_, _, lock)) = &self.user else { return Ok(()) };
        let lock = lock.clone();
        let Some(s) = self.sel.as_mut() else { return Ok(()) };
        let changed = {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            s.folder.sync(false)?
        };
        // this connection's own EXPUNGE, MOVE or APPEND changed the folder without a new look
        let own = s.view.len() != s.folder.msgs.len() || s.view.last() != s.folder.msgs.last().map(|m| &m.uid);
        if !changed && !own {
            return Ok(());
        }
        let mut out = Vec::new();
        if expunges {
            let gone: Vec<usize> = s.view.iter().enumerate().filter(|(_, u)| s.folder.index(**u).is_none()).map(|(i, _)| i).collect();
            for &i in gone.iter().rev() {
                out.extend_from_slice(format!("* {} EXPUNGE\r\n", i + 1).as_bytes());
            }
            if !gone.is_empty() {
                let gone: HashSet<usize> = gone.into_iter().collect();
                let keep: Vec<(u32, (u8, u32))> = s.view.iter().zip(s.told.iter()).enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, (u, t))| (*u, *t)).collect();
                s.view = keep.iter().map(|x| x.0).collect();
                s.told = keep.iter().map(|x| x.1).collect();
            }
        }
        let last = s.view.last().copied().unwrap_or(0);
        let start = s.folder.msgs.partition_point(|m| m.uid <= last);
        let added: Vec<(u32, (u8, u32))> = s.folder.msgs[start..].iter().map(|m| (m.uid, (m.flags, m.kw))).collect();
        for i in 0..s.view.len() {
            if let Some(m) = s.folder.get(s.view[i]) {
                if (m.flags, m.kw) != s.told[i] {
                    s.told[i] = (m.flags, m.kw);
                    let fl = flags_text(&s.folder, m);
                    out.extend_from_slice(format!("* {} FETCH (UID {} FLAGS ({fl}))\r\n", i + 1, m.uid).as_bytes());
                }
            }
        }
        if !added.is_empty() {
            for (u, t) in added {
                s.view.push(u);
                s.told.push(t);
            }
            out.extend_from_slice(format!("* {} EXISTS\r\n", s.view.len()).as_bytes());
            if !self.rev2 {
                out.extend_from_slice(b"* 0 RECENT\r\n");
            }
        }
        if !out.is_empty() {
            self.r.send(&out)?;
        }
        Ok(())
    }

    /// The selected folder's messages a set names, as (message number, UID), in order.
    fn targets(&self, set: &w::SeqSet, uid: bool) -> Vec<(usize, u32)> {
        let Some(s) = &self.sel else { return Vec::new() };
        let mut out = Vec::new();
        if uid {
            let max = s.view.last().copied().unwrap_or(0);
            for (a, b) in set.resolve(max) {
                let from = s.view.partition_point(|&u| u < a);
                for (i, &u) in s.view.iter().enumerate().skip(from) {
                    if u > b {
                        break;
                    }
                    out.push((i + 1, u));
                }
            }
        } else {
            let n = s.view.len() as u32;
            for (a, b) in set.resolve(n) {
                for i in a..=b.min(n) {
                    out.push((i as usize, s.view[i as usize - 1]));
                }
            }
        }
        out
    }

    fn fetch(&mut self, tag: &str, a: &mut Args, uid: bool) -> Res {
        self.need_selected()?;
        a.sp()?;
        let set = a.seq_set()?;
        // message numbers in an empty folder name nothing that can exist (RFC 9051 6.4.5)
        if !uid && self.sel.as_ref().is_some_and(|s| s.view.is_empty()) {
            return Err(Fail::Bad("No messages".into()));
        }
        a.sp()?;
        let mut items = w::fetch_items(a)?;
        // (CHANGEDSINCE n) and the like are read and not used
        if a.more() && a.peek() == Some(b'(') {
            a.at += a.rest().len();
        }
        a.end()?;
        if uid && !items.contains(&Item::Uid) {
            items.insert(0, Item::Uid);
        }
        let (_, lock) = self.root()?;
        let targets = self.targets(&set, uid);
        let (_, offset) = (self.ctx.clock)();
        let utf8 = self.utf8;
        for (n, u) in targets {
            let mut out = Vec::new();
            let r = {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                let s = self.sel.as_mut().expect("selected");
                fetch_one(s, n, u, &items, offset, utf8, &mut out)
            };
            match r {
                Ok(()) => self.r.send(&out)?,
                Err(FetchErr::Gone) => {}
                Err(FetchErr::Cte) => return Err(Fail::No("[UNKNOWN-CTE] A part's encoding is not known".into())),
                Err(FetchErr::Io(e)) => return Err(Fail::Io(e)),
            }
        }
        if uid {
            self.updates(true)?;
        }
        self.send(&format!("{tag} OK {}FETCH completed\r\n", if uid { "UID " } else { "" }))?;
        Ok(Flow::Go)
    }

    fn store(&mut self, tag: &str, a: &mut Args, uid: bool) -> Res {
        self.need_selected()?;
        a.sp()?;
        let set = a.seq_set()?;
        a.sp()?;
        if a.peek() == Some(b'(') {
            // (UNCHANGEDSINCE n): read and not used
            while a.peek().is_some_and(|c| c != b')') {
                a.at += 1;
            }
            a.eat(b')')?;
            a.sp()?;
        }
        let what = a.atom()?.to_ascii_uppercase();
        let (mode, silent) = match what.as_str() {
            "FLAGS" => (0, false),
            "FLAGS.SILENT" => (0, true),
            "+FLAGS" => (1, false),
            "+FLAGS.SILENT" => (1, true),
            "-FLAGS" => (2, false),
            "-FLAGS.SILENT" => (2, true),
            _ => return Err(Fail::Bad(format!("not a STORE item: {what}"))),
        };
        a.sp()?;
        let flags = a.flags()?;
        a.end()?;
        if self.sel.as_ref().is_some_and(|s| s.read_only) {
            return Err(Fail::No("[READ-ONLY] The folder was opened read-only".into()));
        }
        let (_, lock) = self.root()?;
        let targets = self.targets(&set, uid);
        let mut out = Vec::new();
        {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            let s = self.sel.as_mut().expect("selected");
            let (mut bits, mut kw) = (0u8, 0u32);
            for f in &flags {
                match mb::SYSTEM.iter().find(|(_, n)| n.eq_ignore_ascii_case(f)) {
                    Some((b, _)) => bits |= b,
                    None if f.starts_with('\\') => {}
                    None => kw |= s.folder.keyword(f).unwrap_or(0),
                }
            }
            for (n, u) in targets {
                let Some(m) = s.folder.get(u).cloned() else { continue };
                let (nf, nk) = match mode {
                    0 => (bits, kw),
                    1 => (m.flags | bits, m.kw | kw),
                    _ => (m.flags & !bits, m.kw & !kw),
                };
                s.folder.set_flags(u, nf, nk)?;
                if let Some(t) = s.told.get_mut(n - 1) {
                    *t = (nf, nk);
                }
                if !silent {
                    let m = s.folder.get(u).cloned().unwrap_or(m);
                    let fl = flags_text(&s.folder, &m);
                    out.extend_from_slice(format!("* {n} FETCH (FLAGS ({fl}){})\r\n", if uid { format!(" UID {u}") } else { String::new() }).as_bytes());
                }
            }
        }
        if !out.is_empty() {
            self.r.send(&out)?;
        }
        if uid {
            self.updates(true)?;
        }
        self.send(&format!("{tag} OK {}STORE completed\r\n", if uid { "UID " } else { "" }))?;
        Ok(Flow::Go)
    }

    fn copy(&mut self, tag: &str, a: &mut Args, uid: bool, mv: bool) -> Res {
        self.need_selected()?;
        a.sp()?;
        let set = a.seq_set()?;
        a.sp()?;
        let dest = self.name_in(&a.astring()?)?;
        a.end()?;
        let (root, lock) = self.root()?;
        if mv && self.sel.as_ref().is_some_and(|s| s.read_only) {
            return Err(Fail::No("[READ-ONLY] The folder was opened read-only".into()));
        }
        let targets = self.targets(&set, uid);
        let host = self.ctx.settings.hostname.clone();
        let (validity, from, to) = {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            let ddir = mb::dir_of(&root, &dest).map_err(no)?;
            let s = self.sel.as_mut().expect("selected");
            let same = ddir == s.folder.dir;
            let mut other = if same { None } else { Some(Folder::open(&ddir).map_err(|_| Fail::No("[TRYCREATE] No such folder".into()))?) };
            let mut from = Vec::new();
            let mut to = Vec::new();
            for (_, u) in &targets {
                let Some(m) = s.folder.get(*u).cloned() else { continue };
                let nu = match other.as_mut() {
                    Some(d) => d.take(&s.folder, &m, &host)?,
                    None => {
                        // into the same folder: a copy beside it
                        let bytes = s.folder.read(*u)?;
                        let d = s.folder.internal_date(&m);
                        s.folder.append(&bytes, m.flags, m.kw, Some(d), &host)?
                    }
                };
                from.push(*u);
                to.push(nu);
            }
            let validity = other.as_ref().map(|d| d.validity).unwrap_or(s.folder.validity);
            if mv && !from.is_empty() {
                s.folder.remove(&from)?;
            }
            (validity, from, to)
        };
        let code = if from.is_empty() { String::new() } else { format!("[COPYUID {validity} {} {}] ", w::set_text(&from), w::set_text(&to)) };
        if mv {
            if !code.is_empty() {
                self.send(&format!("* OK {code}Moved\r\n"))?;
            }
            // the moved ones are gone now: told at once (MOVE may, RFC 6851 3.3)
            self.updates(true)?;
            self.send(&format!("{tag} OK {}MOVE completed\r\n", if uid { "UID " } else { "" }))?;
        } else {
            self.updates(uid)?;
            self.send(&format!("{tag} OK {code}{}COPY completed\r\n", if uid { "UID " } else { "" }))?;
        }
        Ok(Flow::Go)
    }

    fn expunge(&mut self, tag: &str, only: Option<w::SeqSet>) -> Res {
        self.need_selected()?;
        if self.sel.as_ref().is_some_and(|s| s.read_only) {
            return Err(Fail::No("[READ-ONLY] The folder was opened read-only".into()));
        }
        let (_, lock) = self.root()?;
        let limit: Option<HashSet<u32>> = only.map(|set| self.targets(&set, true).into_iter().map(|(_, u)| u).collect());
        {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            let s = self.sel.as_mut().expect("selected");
            s.folder.sync(true)?;
            let del: Vec<u32> = s.folder.msgs.iter().filter(|m| m.flags & mb::DELETED != 0 && limit.as_ref().is_none_or(|l| l.contains(&m.uid))).map(|m| m.uid).collect();
            s.folder.remove(&del)?;
        }
        self.updates(true)?;
        self.send(&format!("{tag} OK EXPUNGE completed\r\n"))?;
        Ok(Flow::Go)
    }

    fn search(&mut self, tag: &str, a: &mut Args, uid: bool) -> Res {
        self.need_selected()?;
        a.sp()?;
        let (ret, key) = w::search(a).map_err(|e| if e.starts_with("[BADCHARSET") { Fail::No(e) } else { Fail::Bad(e) })?;
        let (_, lock) = self.root()?;
        let (_, offset) = (self.ctx.clock)();
        let mut hits: Vec<u32> = Vec::new();
        {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            let s = self.sel.as_mut().expect("selected");
            let max_uid = s.view.last().copied().unwrap_or(0);
            let n_view = s.view.len() as u32;
            for i in 0..s.view.len() {
                let u = s.view[i];
                let Some(m) = s.folder.get(u).cloned() else { continue };
                let mut lazy = Lazy { bytes: None, part: None };
                if matches(&key, &m, (i + 1) as u32, n_view, max_uid, &mut s.folder, offset, &mut lazy)? {
                    hits.push(if uid { u } else { (i + 1) as u32 });
                }
            }
        }
        let mut o = String::new();
        if ret.on || self.rev2 {
            o += &format!("* ESEARCH (TAG \"{tag}\"){}", if uid { " UID" } else { "" });
            if !hits.is_empty() {
                if ret.min {
                    o += &format!(" MIN {}", hits[0]);
                }
                if ret.max {
                    o += &format!(" MAX {}", hits[hits.len() - 1]);
                }
                if ret.all || !ret.on {
                    o += &format!(" ALL {}", w::set_text(&hits));
                }
            }
            if ret.count {
                o += &format!(" COUNT {}", hits.len());
            }
            o += "\r\n";
        } else {
            o += "* SEARCH";
            for h in &hits {
                o += &format!(" {h}");
            }
            o += "\r\n";
        }
        self.send(&o)?;
        if uid {
            self.updates(true)?;
        }
        self.send(&format!("{tag} OK {}SEARCH completed\r\n", if uid { "UID " } else { "" }))?;
        Ok(Flow::Go)
    }

    fn status_line(&self, root: &Path, lock: &Arc<Mutex<()>>, name: &str, items: &[String]) -> Result<Vec<u8>, Fail> {
        let dir = mb::dir_of(root, name).map_err(no)?;
        let f = {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            Folder::open(&dir).map_err(|_| Fail::No("[NONEXISTENT] No such folder".into()))?
        };
        let mut parts = Vec::new();
        for i in items {
            parts.push(match i.as_str() {
                "MESSAGES" => format!("MESSAGES {}", f.msgs.len()),
                "UIDNEXT" => format!("UIDNEXT {}", f.next),
                "UIDVALIDITY" => format!("UIDVALIDITY {}", f.validity),
                "UNSEEN" => format!("UNSEEN {}", f.unseen()),
                "DELETED" => format!("DELETED {}", f.msgs.iter().filter(|m| m.flags & mb::DELETED != 0).count()),
                "SIZE" => format!("SIZE {}", f.msgs.iter().map(|m| m.size).sum::<u64>()),
                "RECENT" => "RECENT 0".into(),
                _ => return Err(Fail::Bad(format!("not a STATUS item: {i}"))),
            });
        }
        let mut o = b"* STATUS ".to_vec();
        self.name_out(&mut o, name);
        o.extend_from_slice(format!(" ({})\r\n", parts.join(" ")).as_bytes());
        Ok(o)
    }

    fn list(&mut self, tag: &str, verb: &str, a: &mut Args) -> Res {
        let (root, lock) = self.root()?;
        a.sp()?;
        let (mut sel_subscribed, mut sel_special) = (false, false);
        if a.peek() == Some(b'(') {
            a.at += 1;
            while a.peek() != Some(b')') {
                if a.peek() == Some(b' ') {
                    a.at += 1;
                }
                match a.atom()?.to_ascii_uppercase().as_str() {
                    "SUBSCRIBED" => sel_subscribed = true,
                    "SPECIAL-USE" => sel_special = true,
                    "REMOTE" | "RECURSIVEMATCH" => {}
                    o => return Err(Fail::Bad(format!("not a LIST selection: {o}"))),
                }
            }
            a.at += 1;
            a.sp()?;
        }
        let reference = String::from_utf8_lossy(&a.astring()?).into_owned();
        a.sp()?;
        let mut patterns = Vec::new();
        if a.peek() == Some(b'(') {
            a.at += 1;
            while a.peek() != Some(b')') {
                if !patterns.is_empty() {
                    a.sp()?;
                }
                patterns.push(a.pattern()?);
                if patterns.len() > 50 {
                    return Err(Fail::Bad("too many patterns".into()));
                }
            }
            a.at += 1;
        } else {
            patterns.push(a.pattern()?);
        }
        let (mut ret_sub, mut ret_special, mut ret_status) = (sel_subscribed, false, Vec::new());
        if a.more() {
            if !a.atom()?.eq_ignore_ascii_case("RETURN") {
                return Err(Fail::Bad("RETURN was expected".into()));
            }
            a.sp()?;
            a.eat(b'(')?;
            while a.peek() != Some(b')') {
                if a.peek() == Some(b' ') {
                    a.at += 1;
                }
                match a.atom()?.to_ascii_uppercase().as_str() {
                    "SUBSCRIBED" => ret_sub = true,
                    "SPECIAL-USE" => ret_special = true,
                    "CHILDREN" => {}
                    "STATUS" => {
                        a.sp()?;
                        a.eat(b'(')?;
                        while a.peek() != Some(b')') {
                            if !ret_status.is_empty() {
                                a.sp()?;
                            }
                            ret_status.push(a.atom()?.to_ascii_uppercase());
                        }
                        a.at += 1;
                    }
                    o => return Err(Fail::Bad(format!("not a LIST return option: {o}"))),
                }
            }
            a.at += 1;
        }
        a.end()?;
        let lsub = verb == "LSUB";
        // an empty pattern: the delimiter (RFC 9051 6.3.9)
        if patterns.len() == 1 && patterns[0].is_empty() {
            self.send(&format!("* {verb} (\\Noselect) \"/\" \"\"\r\n{tag} OK {verb} completed\r\n"))?;
            return Ok(Flow::Go);
        }
        let all = mb::folders(&root);
        let subs: HashSet<String> = mb::subscriptions(&root).into_iter().collect();
        let mut parents: HashSet<String> = HashSet::new();
        for f in &all {
            let mut p = f.as_str();
            while let Some((up, _)) = p.rsplit_once('/') {
                parents.insert(up.to_string());
                p = up;
            }
        }
        let pats: Vec<String> = patterns.iter().map(|p| {
            let p = String::from_utf8_lossy(p).into_owned();
            let p = if self.utf8 { p } else { w::utf7_decode(&p).unwrap_or(p) };
            let r = if self.utf8 { reference.clone() } else { w::utf7_decode(&reference).unwrap_or(reference.clone()) };
            format!("{r}{p}")
        }).collect();
        let mut out = Vec::new();
        for f in &all {
            let hit = pats.iter().any(|p| {
                let p = if p.len() >= 5 && p.as_bytes()[..5].eq_ignore_ascii_case(b"INBOX") { format!("INBOX{}", &p[5..]) } else { p.clone() };
                glob(p.as_bytes(), f.as_bytes())
            });
            if !hit {
                continue;
            }
            let special = mb::special_use(f);
            if (sel_subscribed || lsub) && !subs.contains(f) {
                continue;
            }
            if sel_special && special.is_none() {
                continue;
            }
            let mut attrs = vec![if parents.contains(f) { "\\HasChildren" } else { "\\HasNoChildren" }];
            if (ret_sub || sel_subscribed) && subs.contains(f) && !lsub {
                attrs.push("\\Subscribed");
            }
            if let Some(su) = special {
                if !lsub || ret_special {
                    attrs.push(su);
                }
            }
            out.extend_from_slice(format!("* {verb} ({}) \"/\" ", attrs.join(" ")).as_bytes());
            self.name_out(&mut out, f);
            out.extend_from_slice(b"\r\n");
            if !ret_status.is_empty() {
                if let Ok(l) = self.status_line(&root, &lock, f, &ret_status) {
                    out.extend_from_slice(&l);
                }
            }
            if out.len() > 1 << 16 {
                self.r.send(&std::mem::take(&mut out))?;
            }
        }
        out.extend_from_slice(format!("{tag} OK {verb} completed\r\n").as_bytes());
        self.r.send(&out)?;
        Ok(Flow::Go)
    }

    fn append(&mut self, tag: &str, a: &mut Args) -> Res {
        let (root, lock) = self.root()?;
        a.sp()?;
        let name = self.name_in(&a.astring()?)?;
        a.sp()?;
        let mut flags = Vec::new();
        if a.peek() == Some(b'(') {
            flags = a.flags()?;
            a.sp()?;
        }
        let mut date = None;
        if a.peek() == Some(b'"') {
            let t = String::from_utf8_lossy(&a.string()?).into_owned();
            date = Some(w::parse_date_time(&t).ok_or_else(|| Fail::Bad(format!("not a date-time: {t}")))?);
            a.sp()?;
        }
        // UTF8 (~{n}) of RFC 6855 is a literal8 in parentheses
        let utf8_form = a.rest().len() >= 5 && a.rest()[..5].eq_ignore_ascii_case(b"UTF8 ");
        if utf8_form {
            a.at += 5;
            a.eat(b'(')?;
        }
        let msg = a.string()?;
        if utf8_form {
            a.eat(b')')?;
        }
        a.end()?;
        if msg.len() as u64 > self.ctx.settings.max_size {
            return Err(Fail::No("[TOOBIG] Larger than allowed".into()));
        }
        let host = self.ctx.settings.hostname.clone();
        let (validity, uid) = {
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            let dir = mb::dir_of(&root, &name).map_err(no)?;
            let same = self.sel.as_ref().is_some_and(|s| s.folder.dir == dir);
            let mut owned;
            let f: &mut Folder = if same {
                &mut self.sel.as_mut().expect("selected").folder
            } else {
                owned = Folder::open(&dir).map_err(|_| Fail::No("[TRYCREATE] No such folder".into()))?;
                &mut owned
            };
            let (mut bits, mut kw) = (0u8, 0u32);
            for fl in &flags {
                match mb::SYSTEM.iter().find(|(_, n)| n.eq_ignore_ascii_case(fl)) {
                    Some((b, _)) => bits |= b,
                    None if fl.starts_with('\\') => {}
                    None => kw |= f.keyword(fl).unwrap_or(0),
                }
            }
            let d = date.map(|d| d.max(0) as u64);
            let uid = f.append(&msg, bits, kw, d, &host).map_err(|e| Fail::No(format!("[SERVERBUG] {e}")))?;
            // the folder looked at again later shows it to this connection as EXISTS
            if same {
                f.sync(true)?;
            }
            (f.validity, uid)
        };
        self.updates(true)?;
        self.send(&format!("{tag} OK [APPENDUID {validity} {uid}] APPEND completed\r\n"))?;
        Ok(Flow::Go)
    }

    fn idle(&mut self, tag: &str) -> Res {
        self.send("+ idling\r\n")?;
        let began = Instant::now();
        loop {
            self.r.io.set_wait(IDLE_LOOK);
            match self.r.line(LINE_MAX) {
                Ok(Some(Ok(l))) => {
                    let t = String::from_utf8_lossy(&l);
                    if t.trim().eq_ignore_ascii_case("DONE") {
                        self.send(&format!("{tag} OK IDLE terminated\r\n"))?;
                        return Ok(Flow::Go);
                    }
                    return Err(Fail::Bad("DONE was expected".into()));
                }
                Ok(Some(Err(()))) => return Err(Fail::Bad("DONE was expected".into())),
                Ok(None) => return Ok(Flow::Close),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if began.elapsed() > AFTER_LOGIN {
                        self.send("* BYE IDLE too long\r\n")?;
                        return Ok(Flow::Close);
                    }
                    self.updates(true)?;
                }
                Err(e) => return Err(Fail::Io(e)),
            }
        }
    }
}

/// `*` any characters, `%` any but the delimiter (RFC 9051 6.3.9). One row of a table, so
/// a pattern of p characters against a name of n is p × n steps, never more.
pub fn glob(p: &[u8], s: &[u8]) -> bool {
    if p.len() > 1024 {
        return false;
    }
    // row[j]: the pattern so far matches s[..j]
    let mut row = vec![false; s.len() + 1];
    row[0] = true;
    for &c in p {
        let mut next = vec![false; s.len() + 1];
        match c {
            b'*' => {
                next[0] = row[0];
                for j in 1..=s.len() {
                    next[j] = row[j] || next[j - 1];
                }
            }
            b'%' => {
                next[0] = row[0];
                for j in 1..=s.len() {
                    next[j] = row[j] || (next[j - 1] && s[j - 1] != b'/');
                }
            }
            _ => {
                for j in 1..=s.len() {
                    next[j] = row[j - 1] && s[j - 1] == c;
                }
            }
        }
        row = next;
    }
    row[s.len()]
}

fn flags_text(f: &Folder, m: &Msg) -> String {
    let mut v: Vec<&str> = mb::SYSTEM.iter().filter(|(b, _)| m.flags & b != 0).map(|(_, n)| *n).collect();
    v.extend(f.keyword_names(m.kw));
    v.join(" ")
}

enum FetchErr {
    Gone,
    Cte,
    Io(io::Error),
}

impl From<io::Error> for FetchErr {
    fn from(e: io::Error) -> FetchErr {
        if e.kind() == io::ErrorKind::NotFound {
            FetchErr::Gone
        } else {
            FetchErr::Io(e)
        }
    }
}

fn fetch_one(s: &mut Selected, n: usize, u: u32, items: &[Item], offset: i32, utf8: bool, out: &mut Vec<u8>) -> Result<(), FetchErr> {
    let Some(m) = s.folder.get(u).cloned() else { return Err(FetchErr::Gone) };
    let needs_bytes = items.iter().any(|i| matches!(i, Item::Envelope | Item::Structure(_) | Item::Body { .. } | Item::BinarySize(_)));
    let bytes = if needs_bytes { Some(s.folder.read(u)?) } else { None };
    let part = bytes.as_ref().map(|b| mime::parse(b));
    let mut flags_now = (m.flags, m.kw);
    // a body fetched (not PEEK) is seen
    let sets_seen = !s.read_only && m.flags & mb::SEEN == 0 && items.iter().any(|i| matches!(i, Item::Body { peek: false, .. }));
    if sets_seen {
        s.folder.set_flags(u, m.flags | mb::SEEN, m.kw)?;
        flags_now.0 |= mb::SEEN;
        if let Some(t) = s.told.get_mut(n - 1) {
            *t = flags_now;
        }
    }
    out.extend_from_slice(format!("* {n} FETCH (").as_bytes());
    let mut first = true;
    let mut flags_said = false;
    let mut items: Vec<&Item> = items.iter().collect();
    if sets_seen && !items.iter().any(|i| matches!(i, Item::Flags)) {
        items.push(&Item::Flags);
    }
    for it in items {
        if !first {
            out.push(b' ');
        }
        first = false;
        match it {
            Item::Uid => out.extend_from_slice(format!("UID {u}").as_bytes()),
            Item::Flags => {
                if flags_said {
                    out.pop();
                    continue;
                }
                flags_said = true;
                let mm = Msg { flags: flags_now.0, kw: flags_now.1, ..m.clone() };
                out.extend_from_slice(format!("FLAGS ({})", flags_text(&s.folder, &mm)).as_bytes());
            }
            Item::InternalDate => out.extend_from_slice(format!("INTERNALDATE {}", w::date_time(s.folder.internal_date(&m) as i64, offset)).as_bytes()),
            Item::Size => out.extend_from_slice(format!("RFC822.SIZE {}", bytes.as_ref().map(|b| b.len() as u64).unwrap_or(m.size)).as_bytes()),
            Item::ModSeq => out.extend_from_slice(b"MODSEQ (1)"),
            Item::Envelope => {
                out.extend_from_slice(b"ENVELOPE ");
                let b = bytes.as_ref().expect("read");
                envelope(out, &mime::fields(&b[..part.as_ref().expect("parsed").body]), utf8);
            }
            Item::Structure(ext) => {
                out.extend_from_slice(if *ext { b"BODYSTRUCTURE " } else { b"BODY " });
                structure(out, bytes.as_ref().expect("read"), part.as_ref().expect("parsed"), *ext, utf8);
            }
            Item::BinarySize(path) => {
                let b = bytes.as_ref().expect("read");
                let p = part.as_ref().expect("parsed").find(path).ok_or(FetchErr::Gone)?;
                let d = p.decoded(b).ok_or(FetchErr::Cte)?;
                out.extend_from_slice(format!("BINARY.SIZE[{}] {}", path.iter().map(u32::to_string).collect::<Vec<_>>().join("."), d.len()).as_bytes());
            }
            Item::Body { path, section, partial, binary, name, .. } => {
                let b = bytes.as_ref().expect("read");
                let root = part.as_ref().expect("parsed");
                let data: Option<Vec<u8>> = section_bytes(b, root, path, section, *binary)?;
                let label = if name.is_empty() { w::item_name(path, section, *partial, *binary) } else { name.clone() };
                out.extend_from_slice(label.as_bytes());
                out.push(b' ');
                match data {
                    None => out.extend_from_slice(b"NIL"),
                    Some(d) => {
                        let d = match partial {
                            Some((st, len)) => {
                                let st = (*st as usize).min(d.len());
                                let en = st.saturating_add(*len as usize).min(d.len());
                                d[st..en].to_vec()
                            }
                            None => d,
                        };
                        if *binary && d.contains(&0) {
                            out.extend_from_slice(format!("~{{{}}}\r\n", d.len()).as_bytes());
                        } else {
                            out.extend_from_slice(format!("{{{}}}\r\n", d.len()).as_bytes());
                        }
                        out.extend_from_slice(&d);
                    }
                }
            }
        }
    }
    out.extend_from_slice(b")\r\n");
    Ok(())
}

fn section_bytes(b: &[u8], root: &mime::Part, path: &[u32], s: &Section, binary: bool) -> Result<Option<Vec<u8>>, FetchErr> {
    let Some(p) = root.find(path) else { return Ok(None) };
    if binary {
        return p.decoded(b).map(Some).ok_or(FetchErr::Cte);
    }
    // HEADER and TEXT of a part are those of the message inside it (message/rfc822)
    let msg = if path.is_empty() { Some(root) } else { p.inner.as_deref() };
    Ok(match s {
        Section::All => Some(if path.is_empty() { b.to_vec() } else { b[p.body..p.end].to_vec() }),
        Section::Mime => Some(b[p.start..p.body].to_vec()),
        Section::Header => msg.map(|t| b[t.start..t.body].to_vec()),
        Section::Text => msg.map(|t| b[t.body..t.end].to_vec()),
        Section::HeaderFields(names, not) => msg.map(|t| header_fields(&b[t.start..t.body], names, *not)),
    })
}

/// The header's lines (with their folded continuations) whose names are, or are not, in `names`;
/// then the empty line.
fn header_fields(head: &[u8], names: &[String], not: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut keep = false;
    for line in head.split_inclusive(|&c| c == b'\n') {
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        if !line.starts_with(b" ") && !line.starts_with(b"\t") {
            let name = line.split(|&c| c == b':').next().unwrap_or(b"");
            let name = String::from_utf8_lossy(name).trim().to_string();
            keep = names.iter().any(|n| n.eq_ignore_ascii_case(&name)) != not;
        }
        if keep {
            out.extend_from_slice(line);
        }
    }
    out.extend_from_slice(b"\r\n");
    out
}

fn envelope(out: &mut Vec<u8>, f: &[(String, String)], utf8: bool) {
    let ns = |out: &mut Vec<u8>, v: Option<&str>| w::nstring(out, v.map(str::as_bytes), utf8);
    let addrs = |out: &mut Vec<u8>, v: Option<&str>| {
        let list = v.map(mime::addresses).unwrap_or_default();
        if list.is_empty() {
            out.extend_from_slice(b"NIL");
            return;
        }
        out.push(b'(');
        for a in list {
            out.push(b'(');
            w::nstring(out, a.name.as_deref().map(str::as_bytes), utf8);
            out.extend_from_slice(b" NIL ");
            w::nstring(out, a.mailbox.as_deref().map(str::as_bytes), utf8);
            out.push(b' ');
            w::nstring(out, a.host.as_deref().map(str::as_bytes), utf8);
            out.push(b')');
        }
        out.push(b')');
    };
    let from = mime::field(f, "From");
    out.push(b'(');
    ns(out, mime::field(f, "Date"));
    out.push(b' ');
    ns(out, mime::field(f, "Subject"));
    out.push(b' ');
    addrs(out, from);
    out.push(b' ');
    addrs(out, mime::field(f, "Sender").or(from));
    out.push(b' ');
    addrs(out, mime::field(f, "Reply-To").or(from));
    for h in ["To", "Cc", "Bcc"] {
        out.push(b' ');
        addrs(out, mime::field(f, h));
    }
    out.push(b' ');
    ns(out, mime::field(f, "In-Reply-To"));
    out.push(b' ');
    ns(out, mime::field(f, "Message-ID"));
    out.push(b')');
}

fn params(out: &mut Vec<u8>, p: &[(String, String)], utf8: bool) {
    if p.is_empty() {
        out.extend_from_slice(b"NIL");
        return;
    }
    out.push(b'(');
    for (i, (k, v)) in p.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        w::string(out, k.to_ascii_uppercase().as_bytes(), utf8);
        out.push(b' ');
        w::string(out, v.as_bytes(), utf8);
    }
    out.push(b')');
}

fn disposition(out: &mut Vec<u8>, f: &[(String, String)], utf8: bool) {
    match mime::field(f, "Content-Disposition") {
        Some(v) => {
            let (t, _, _) = mime::content_type(&format!("{}/x", v.split(';').next().unwrap_or("")));
            let (_, _, p) = mime::content_type(&format!("x/x;{}", v.split_once(';').map(|x| x.1).unwrap_or("")));
            out.push(b'(');
            w::string(out, t.to_ascii_uppercase().as_bytes(), utf8);
            out.push(b' ');
            params(out, &p, utf8);
            out.push(b')');
        }
        None => out.extend_from_slice(b"NIL"),
    }
}

/// BODY / BODYSTRUCTURE (RFC 9051 7.5.2).
fn structure(out: &mut Vec<u8>, b: &[u8], p: &mime::Part, ext: bool, utf8: bool) {
    let f = p.fields(b);
    out.push(b'(');
    if !p.kids.is_empty() {
        for k in &p.kids {
            structure(out, b, k, ext, utf8);
        }
        out.push(b' ');
        w::string(out, p.sub.to_ascii_uppercase().as_bytes(), utf8);
        if ext {
            out.push(b' ');
            params(out, &p.params, utf8);
            out.push(b' ');
            disposition(out, &f, utf8);
            out.push(b' ');
            w::nstring(out, mime::field(&f, "Content-Language").map(str::as_bytes), utf8);
            out.push(b' ');
            w::nstring(out, mime::field(&f, "Content-Location").map(str::as_bytes), utf8);
        }
        out.push(b')');
        return;
    }
    w::string(out, p.kind.to_ascii_uppercase().as_bytes(), utf8);
    out.push(b' ');
    w::string(out, p.sub.to_ascii_uppercase().as_bytes(), utf8);
    out.push(b' ');
    let mut ps = p.params.clone();
    if p.kind == "text" && !ps.iter().any(|(k, _)| k == "charset") {
        ps.push(("charset".into(), "us-ascii".into()));
    }
    params(out, &ps, utf8);
    out.push(b' ');
    w::nstring(out, mime::field(&f, "Content-ID").map(str::as_bytes), utf8);
    out.push(b' ');
    w::nstring(out, mime::field(&f, "Content-Description").map(str::as_bytes), utf8);
    out.push(b' ');
    w::string(out, p.encoding(b).to_ascii_uppercase().as_bytes(), utf8);
    let body = &b[p.body..p.end];
    out.extend_from_slice(format!(" {}", body.len()).as_bytes());
    if let Some(inner) = &p.inner {
        out.push(b' ');
        envelope(out, &inner.fields(b), utf8);
        out.push(b' ');
        structure(out, b, inner, ext, utf8);
        out.extend_from_slice(format!(" {}", lines(body)).as_bytes());
    } else if p.kind == "text" {
        out.extend_from_slice(format!(" {}", lines(body)).as_bytes());
    }
    if ext {
        out.push(b' ');
        w::nstring(out, mime::field(&f, "Content-MD5").map(str::as_bytes), utf8);
        out.push(b' ');
        disposition(out, &f, utf8);
        out.push(b' ');
        w::nstring(out, mime::field(&f, "Content-Language").map(str::as_bytes), utf8);
        out.push(b' ');
        w::nstring(out, mime::field(&f, "Content-Location").map(str::as_bytes), utf8);
    }
    out.push(b')');
}

fn lines(b: &[u8]) -> usize {
    let n = b.iter().filter(|&&c| c == b'\n').count();
    if !b.is_empty() && !b.ends_with(b"\n") {
        n + 1
    } else {
        n
    }
}

// ------------------------------------------------------------------ SEARCH

struct Lazy {
    bytes: Option<Vec<u8>>,
    part: Option<mime::Part>,
}

impl Lazy {
    fn get(&mut self, f: &mut Folder, uid: u32) -> io::Result<(&[u8], &mime::Part)> {
        if self.bytes.is_none() {
            let b = f.read(uid)?;
            self.part = Some(mime::parse(&b));
            self.bytes = Some(b);
        }
        Ok((self.bytes.as_deref().expect("read"), self.part.as_ref().expect("parsed")))
    }
}

/// The day of a Date: header in its own zone (RFC 9051 6.4.4: time and zone disregarded).
pub fn sent_day(v: &str) -> Option<i64> {
    let v = v.split_once(',').map(|x| x.1).unwrap_or(v);
    let mut it = v.split_whitespace();
    let d: i64 = it.next()?.parse().ok()?;
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|x| it.clone().next().is_some_and(|t| t.len() >= 3 && t[..3].eq_ignore_ascii_case(x)))? as i64 + 1;
    it.next();
    let mut y: i64 = it.next()?.parse().ok()?;
    if y < 50 {
        y += 2000;
    } else if y < 1000 {
        y += 1900;
    }
    Some(phai_sys::tz::days_from_civil(y, m, d))
}

#[allow(clippy::too_many_arguments)]
fn matches(k: &Key, m: &Msg, msn: u32, n: u32, max_uid: u32, f: &mut Folder, offset: i32, lazy: &mut Lazy) -> io::Result<bool> {
    let day_cmp = |which: u8, day: i64, want: i64| match which {
        0 => day < want,
        1 => day == want,
        _ => day >= want,
    };
    Ok(match k {
        Key::All | Key::Old => true,
        Key::New | Key::Recent => false,
        Key::Flag(name, on) => {
            let bit = mb::SYSTEM.iter().find(|(_, x)| x.eq_ignore_ascii_case(name)).map(|(b, _)| *b).unwrap_or(0);
            (m.flags & bit != 0) == *on
        }
        Key::Keyword(kw, on) => {
            let has = f.keyword_names(m.kw).iter().any(|x| x.eq_ignore_ascii_case(kw));
            has == *on
        }
        Key::Larger(s) => m.size > *s,
        Key::Smaller(s) => m.size < *s,
        Key::Uid(set) => set.resolve(max_uid).iter().any(|&(a, b)| m.uid >= a && m.uid <= b),
        Key::Seq(set) => set.resolve(n).iter().any(|&(a, b)| msn >= a && msn <= b),
        Key::Date(which, want) => {
            let t = f.internal_date(m) as i64 + offset as i64;
            day_cmp(*which, t.div_euclid(86400), *want)
        }
        Key::Sent(which, want) => {
            let (b, p) = lazy.get(f, m.uid)?;
            match mime::field(&mime::fields(&b[..p.body]), "Date").and_then(sent_day) {
                Some(d) => day_cmp(*which, d, *want),
                None => false,
            }
        }
        Key::Header(name, text) => {
            let (b, p) = lazy.get(f, m.uid)?;
            let fl = mime::fields(&b[..p.body]);
            fl.iter().filter(|(nn, _)| nn.eq_ignore_ascii_case(name)).any(|(_, v)| lower_has(&mime::decode_words(v), text))
        }
        Key::Body(text) | Key::Text(text) => {
            let is_text = matches!(k, Key::Text(_));
            let (b, p) = lazy.get(f, m.uid)?;
            let mut s = String::new();
            if is_text {
                for (nn, v) in mime::fields(&b[..p.body]) {
                    s += &format!("{nn}: {}\n", mime::decode_words(&v));
                }
            }
            mime::texts(b, p, &mut s, 32 << 20);
            lower_has(&s, text)
        }
        Key::Not(x) => !matches(x, m, msn, n, max_uid, f, offset, lazy)?,
        Key::Or(x, y) => matches(x, m, msn, n, max_uid, f, offset, lazy)? || matches(y, m, msn, n, max_uid, f, offset, lazy)?,
        Key::And(v) => {
            for x in v {
                if !matches(x, m, msn, n, max_uid, f, offset, lazy)? {
                    return Ok(false);
                }
            }
            true
        }
    })
}
