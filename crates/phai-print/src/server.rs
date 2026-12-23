//! The office's print server (blueprint 10.2, พม1): IPP's receiving side (RFC 8010, RFC 8011) in
//! front of the office's real printers. People's computers send their jobs here; each job goes onto
//! the disk ([`crate::spool`]) before it is acknowledged, and one sender per printer passes the jobs
//! on, one at a time, to the printer behind it, waiting while the printer is off or busy.
//!
//! The printers shared are in `/etc/phai/print-server.conf`:
//!
//! ```text
//! listen = 0.0.0.0:631
//! spool = /var/spool/phai-print
//! [queue]
//! name = office                       # the address: ipp://SERVER:631/printers/office
//! title = เครื่องพิมพ์ชั้น 2
//! uri = ipp://192.168.1.40/ipp/print  # the real printer
//! ```
//!
//! Operations answered: Print-Job, Validate-Job, Get-Printer-Attributes, Get-Jobs,
//! Get-Job-Attributes, Cancel-Job (the set IPP Everywhere's clients use; RFC 8011 4.2, 4.3).
//! Get-Printer-Attributes answers with what the real printer last said of itself (kept on disk, so
//! it is known while the printer is off), with this server's own address, queue and state put in.
//!
//! พม3: the same port takes `ipps` too (RFC 7472: TLS from the first byte, with the certificate
//! phaid makes for the role from the office's authority), and `allow = GROUP, GROUP` makes printing
//! a right of those groups of Phai Directory: the person signs in by HTTP Basic inside TLS only
//! ([`crate::access`]), a request that needs it over plain `ipp` is told to come by TLS (426), and
//! the job is recorded as theirs, with the pages the printer says it printed.

use crate::ipp::{self, status, Attr, HeadLimits, Message};
use crate::spool::{self, Job, Limits, Refuse, Spool, State};
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq)]
pub struct Queue {
    pub name: String,
    pub title: String,
    pub uri: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: String,
    pub spool: PathBuf,
    pub limits: Limits,
    /// How long a job may wait for its printer before it is given up (seconds).
    pub max_wait: u64,
    pub queues: Vec<Queue>,
    /// Share the IPP printers found on the LAN at start too (`find = yes`, the default), so the
    /// role works the moment it is turned on; `no`: only the queues written here.
    pub find: bool,
    /// The groups of Phai Directory whose people may print (`allow = office, accounting`); empty:
    /// anyone on the office's networks, with no sign-in.
    pub allow: Vec<String>,
    /// Where the people are (the system's files; a test's own).
    pub people: crate::access::Files,
    /// ipps's certificate (DER), its P-256 key (32 bytes) and the authority that signed it: made by
    /// phaid for the role; looked at again when the certificate's file changes.
    pub cert: PathBuf,
    pub key: PathBuf,
    pub ca: PathBuf,
    /// The administrator's token (not in the file: made at each start, kept in the spool's
    /// `admin-token`, readable by root and phai-print only): a request from this machine itself
    /// with `Authorization: Bearer TOKEN` may cancel anyone's job and print without a sign-in,
    /// as งานพิมพ์ไผ่'s window does.
    pub admin_token: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: "0.0.0.0:631".into(),
            spool: "/var/spool/phai-print".into(),
            limits: Limits::default(),
            max_wait: 24 * 3600,
            queues: Vec::new(),
            find: true,
            allow: Vec::new(),
            people: crate::access::Files::default(),
            cert: TLS_CERT.into(),
            key: TLS_KEY.into(),
            ca: TLS_CA.into(),
            admin_token: None,
        }
    }
}

pub const CONFIG: &str = "/etc/phai/print-server.conf";
/// The role's certificate and key, made by phaid (crates/phaid/src/https.rs, print_cert).
pub const TLS_CERT: &str = "/etc/phai/tls/print.der";
pub const TLS_KEY: &str = "/etc/phai/tls/print.key";
pub const TLS_CA: &str = "/etc/phai/tls/ca.der";

fn queue_name(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !n.starts_with('-')
}

impl Config {
    /// The file's text; a key it does not know, a bad value or a queue without its `uri` is an
    /// error that names the line, so a typing slip is seen rather than silently ignored.
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c = Config::default();
        let mut q: Option<Queue> = None;
        let num = |v: &str, line: usize| v.parse::<u64>().map_err(|_| format!("line {line}: {v:?} is not a number"));
        let finish = |q: Option<Queue>, c: &mut Config| -> Result<(), String> {
            if let Some(q) = q {
                if !queue_name(&q.name) {
                    return Err(format!("queue {:?}: a name is 1-32 of a-z, 0-9 and -", q.name));
                }
                // the printers behind the server are reached by plain ipp (an ipps:// one is a print server)
                if !crate::printers::usable_uri(&q.uri) || crate::split_uri(&q.uri).is_none() {
                    return Err(format!("queue {}: uri {:?} is not ipp:// or http://", q.name, q.uri));
                }
                if c.queues.iter().any(|x| x.name == q.name) {
                    return Err(format!("queue {} is named twice", q.name));
                }
                c.queues.push(q);
            }
            Ok(())
        };
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let l = raw.split_once('#').map_or(raw, |(a, _)| a).trim();
            if l.is_empty() {
                continue;
            }
            if l == "[queue]" {
                finish(q.take(), &mut c)?;
                q = Some(Queue { name: String::new(), title: String::new(), uri: String::new() });
                continue;
            }
            let (k, v) = l.split_once('=').map(|(k, v)| (k.trim(), v.trim())).ok_or(format!("line {line}: not key = value"))?;
            match (&mut q, k) {
                (Some(q), "name") => q.name = v.into(),
                (Some(q), "title") => q.title = v.into(),
                (Some(q), "uri") => q.uri = v.into(),
                (None, "listen") => c.listen = v.into(),
                (None, "spool") => c.spool = v.into(),
                (None, "max_job_mb") => c.limits.job_bytes = num(v, line)?.min(1 << 20) << 20,
                (None, "max_spool_mb") => c.limits.spool_bytes = num(v, line)?.min(1 << 24) << 20,
                (None, "max_jobs") => c.limits.pending = num(v, line)?.clamp(1, 100_000) as usize,
                (None, "max_wait_hours") => c.max_wait = num(v, line)?.clamp(1, 24 * 30) * 3600,
                (None, "find") => {
                    c.find = match v {
                        "yes" => true,
                        "no" => false,
                        _ => return Err(format!("line {line}: find is yes or no")),
                    }
                }
                (None, "allow") => {
                    c.allow = v.split([',', ' ']).filter(|g| !g.is_empty()).map(String::from).collect();
                    if let Some(bad) = c.allow.iter().find(|g| g.len() > 32 || !g.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')) {
                        return Err(format!("line {line}: {bad:?} is not a group's name"));
                    }
                }
                (None, "keep_days") => c.limits.keep_secs = num(v, line)?.clamp(1, 3650) * 86400,
                _ => return Err(format!("line {line}: {k:?} is not known here")),
            }
        }
        finish(q, &mut c)?;
        Ok(c)
    }
}

impl Config {
    /// The file again, as [`Config::parse`] reads it: what differs from the defaults, then each
    /// queue (งานพิมพ์ไผ่'s window writes it so).
    pub fn to_text(&self) -> String {
        let d = Config::default();
        let mut t = String::from("# The office's print server (phai-print serve); งานพิมพ์ไผ่ · Phai Print writes this file.\n");
        t += &format!("listen = {}\nspool = {}\nfind = {}\n", self.listen, self.spool.display(), if self.find { "yes" } else { "no" });
        if !self.allow.is_empty() {
            t += &format!("allow = {}\n", self.allow.join(", "));
        }
        if self.limits.job_bytes != d.limits.job_bytes {
            t += &format!("max_job_mb = {}\n", self.limits.job_bytes >> 20);
        }
        if self.limits.spool_bytes != d.limits.spool_bytes {
            t += &format!("max_spool_mb = {}\n", self.limits.spool_bytes >> 20);
        }
        if self.limits.pending != d.limits.pending {
            t += &format!("max_jobs = {}\n", self.limits.pending);
        }
        if self.max_wait != d.max_wait {
            t += &format!("max_wait_hours = {}\n", self.max_wait / 3600);
        }
        if self.limits.keep_secs != d.limits.keep_secs {
            t += &format!("keep_days = {}\n", self.limits.keep_secs / 86400);
        }
        for q in &self.queues {
            // a title is one line, without the comment mark the reader cuts at
            let title = spool::one_line(&q.title, 120).replace('#', " ");
            t += &format!("\n[queue]\nname = {}\ntitle = {}\nuri = {}\n", q.name, title.trim(), q.uri);
        }
        t
    }
}

/// What a real printer last said of itself.
#[derive(Debug, Clone, Default)]
pub struct Printer {
    /// Its printer attributes group.
    pub attrs: Vec<Attr>,
    /// Whether it answered the last time it was asked, and when that was.
    pub reachable: bool,
    pub asked: u64,
}

impl Printer {
    fn get(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    pub fn formats(&self) -> Vec<String> {
        self.get("document-format-supported").map(|a| a.text()).unwrap_or_default()
    }
}

pub struct Server {
    pub conf: Config,
    pub spool: Mutex<Spool>,
    /// Woken when a job comes in or is canceled.
    pub wake: Condvar,
    pub printers: Mutex<HashMap<String, Printer>>,
    started: u64,
    connections: AtomicUsize,
    /// ipps's settings and when the certificate's file was last changed.
    tls: Mutex<Option<(SystemTime, Arc<phai_tls::server::ServerConfig>)>>,
}

/// How many connections are served at once; more are told 503 and closed.
const MAX_CONNECTIONS: usize = 32;

/// How long a sender waits after its printer did not answer: 30 s, doubling, to 5 minutes.
fn backoff(n: u32) -> u64 {
    (30u64 << n.min(4)).min(300)
}

impl Server {
    pub fn new(conf: Config) -> io::Result<Arc<Server>> {
        let spool = Spool::open(&conf.spool, conf.limits)?;
        let mut printers = HashMap::new();
        for q in &conf.queues {
            let mut p = Printer::default();
            if let Ok(b) = std::fs::read(conf.spool.join(format!("{}.printer", q.name))) {
                if let Ok(m) = Message::parse(&b) {
                    p.attrs = m.group(ipp::PRINTER).cloned().unwrap_or_default();
                }
            }
            printers.insert(q.name.clone(), p);
        }
        Ok(Arc::new(Server { conf, spool: Mutex::new(spool), wake: Condvar::new(), printers: Mutex::new(printers), started: spool::now(), connections: AtomicUsize::new(0), tls: Mutex::new(None) }))
    }

    fn queue(&self, name: &str) -> Option<&Queue> {
        self.conf.queues.iter().find(|q| q.name == name)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Spool> {
        self.spool.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn printer(&self, name: &str) -> Printer {
        self.printers.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().unwrap_or_default()
    }

    /// The queue a request's path names: `/printers/NAME`, or `/ipp/print` for the first queue (the
    /// path IPP Everywhere's clients try first); `/jobs/...` names no queue (a job-uri).
    fn path_queue(&self, path: &str) -> Result<Option<&Queue>, ()> {
        let path = path.trim_end_matches('/');
        if let Some(n) = path.strip_prefix("/printers/") {
            let n = n.split('/').next().unwrap_or("");
            return self.queue(n).map(Some).ok_or(());
        }
        if path == "/ipp/print" {
            return self.conf.queues.first().map(Some).ok_or(());
        }
        if path == "/jobs" || path.starts_with("/jobs/") {
            return Ok(None);
        }
        Err(())
    }

    /// Answers one IPP request that came to `path` on `host` (the Host header, for the addresses
    /// given back); `doc` is the rest of the body (a Print-Job's document).
    pub fn handle(&self, path: &str, host: &str, req: &Message, doc: &mut dyn Read, expect: u64) -> Message {
        self.handle_as(path, &format!("ipp://{host}"), req, doc, expect, None, false)
    }

    /// [`Server::handle`] for the person `who` signed in (None: no one), the addresses given back
    /// starting with `base` (`ipp://HOST` or `ipps://HOST`); `admin`: the administrator's token came.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_as(&self, path: &str, base: &str, req: &Message, doc: &mut dyn Read, expect: u64, who: Option<&str>, admin: bool) -> Message {
        let th = req.op_attr("attributes-natural-language").and_then(|a| a.text().into_iter().next()).is_some_and(|l| l.starts_with("th"));
        let say = |en: &str, thai: &str| if th { thai.to_string() } else { en.to_string() };
        if req.version.0 != 1 && req.version.0 != 2 {
            return Message::response(req, status::VERSION_NOT_SUPPORTED, "IPP 1.1 and 2.0 only");
        }
        // RFC 8011 4.1.4.1: attributes-charset then attributes-natural-language come first
        let ops = req.group(ipp::OPERATION).cloned().unwrap_or_default();
        if ops.len() < 2 || ops[0].name != "attributes-charset" || ops[1].name != "attributes-natural-language" {
            return Message::response(req, status::BAD_REQUEST, "attributes-charset and attributes-natural-language must come first");
        }
        let cs = ops[0].text().into_iter().next().unwrap_or_default().to_ascii_lowercase();
        if cs != "utf-8" && cs != "us-ascii" {
            return Message::response(req, status::CHARSET_NOT_SUPPORTED, "utf-8 only");
        }
        let Ok(queue) = self.path_queue(path) else {
            return Message::response(req, status::NOT_FOUND, &say("no such printer here", "ไม่มีเครื่องพิมพ์นี้ที่เซิร์ฟเวอร์"));
        };
        let base = base.to_string();
        match req.code {
            ipp::PRINT_JOB | ipp::VALIDATE_JOB => {
                let Some(q) = queue else { return Message::response(req, status::NOT_FOUND, "a printer's address is needed") };
                self.print(req, q, &base, doc, expect, &say, who)
            }
            ipp::GET_PRINTER_ATTRIBUTES => {
                let Some(q) = queue else { return Message::response(req, status::NOT_FOUND, "a printer's address is needed") };
                self.printer_attributes(req, q, &base)
            }
            ipp::GET_JOBS => self.get_jobs(req, queue, &base, who),
            ipp::GET_JOB_ATTRIBUTES | ipp::CANCEL_JOB => {
                let id = req.op_attr("job-id").and_then(|a| a.int()).or_else(|| {
                    let u = req.op_attr("job-uri")?.text().into_iter().next()?;
                    u.rsplit('/').next()?.parse().ok()
                });
                let Some(id) = id.filter(|i| *i > 0).map(|i| i as u32) else { return Message::response(req, status::BAD_REQUEST, "job-id or job-uri is needed") };
                let job = self.lock().get(id).cloned().filter(|j| queue.is_none_or(|q| q.name == j.queue));
                let Some(job) = job else { return Message::response(req, status::NOT_FOUND, &say("no such job", "ไม่มีงานนี้")) };
                if req.code == ipp::GET_JOB_ATTRIBUTES {
                    let mut r = Message::response(req, status::OK, "");
                    r.groups.push((ipp::JOB, job_attrs(&job, &base, &requested(req), self.uptime())));
                    return r;
                }
                if job.state.finished() {
                    return Message::response(req, status::NOT_POSSIBLE, &say("the job has finished already", "งานนี้จบไปแล้ว"));
                }
                // the person signed in, else the name the request gives (no sign-in asked)
                let who = who.map(String::from).unwrap_or_else(|| spool::one_line(&req.op_attr("requesting-user-name").and_then(|a| a.text().into_iter().next()).unwrap_or_default(), 255));
                if !admin && !job.user.is_empty() && (job.signed || job.user != "anonymous") && who != job.user {
                    return Message::response(req, status::FORBIDDEN, &say("only the person who sent it may cancel it", "ยกเลิกได้เฉพาะคนที่สั่งพิมพ์"));
                }
                if let Err(e) = self.lock().set(id, |j| {
                    j.state = State::Canceled;
                    j.reason = "job-canceled-by-user".into();
                }) {
                    return Message::response(req, status::INTERNAL, &e.to_string());
                }
                self.wake.notify_all();
                Message::response(req, status::OK, "")
            }
            _ => Message::response(req, status::OPERATION_NOT_SUPPORTED, ""),
        }
    }

    fn uptime(&self) -> i32 {
        (spool::now().saturating_sub(self.started) as i32).max(1)
    }

    #[allow(clippy::too_many_arguments)]
    fn print(&self, req: &Message, q: &Queue, base: &str, doc: &mut dyn Read, expect: u64, say: &dyn Fn(&str, &str) -> String, who: Option<&str>) -> Message {
        let text = |n: &str| req.op_attr(n).and_then(|a| a.text().into_iter().next());
        let format = text("document-format").unwrap_or_else(|| "application/octet-stream".into());
        if text("compression").is_some_and(|c| c != "none") {
            return Message::response(req, 0x040F, "compression: none only");
        }
        let formats = self.printer(&q.name).formats();
        // a printer never reached is not judged: its job waits and its own answer is kept
        if format != "application/octet-stream" && !formats.is_empty() && !formats.iter().any(|f| f.eq_ignore_ascii_case(&format)) {
            let mut r = Message::response(req, status::FORMAT_NOT_SUPPORTED, &say(&format!("this printer takes {}", formats.join(", ")), &format!("เครื่องพิมพ์นี้รับเอกสารแบบ {} เท่านั้น", formats.join(", "))));
            r.groups.push((ipp::UNSUPPORTED_GROUP, vec![Attr::new(ipp::MIME, "document-format", format.as_bytes())]));
            return r;
        }
        if !self.lock().accepting() {
            return Message::response(req, status::BUSY, &say("the queue is full; try again later", "คิวเต็ม ลองใหม่อีกครู่"));
        }
        if req.code == ipp::VALIDATE_JOB {
            return Message::response(req, status::OK, "");
        }
        let id = match self.lock().reserve(expect) {
            Ok(id) => id,
            Err(Refuse::TooLarge) => return Message::response(req, status::TOO_LARGE, &say("the document is too large", "เอกสารใหญ่เกินที่ตั้งไว้")),
            Err(Refuse::Full) => return Message::response(req, status::BUSY, &say("the queue is full; try again later", "คิวเต็ม ลองใหม่อีกครู่")),
            Err(Refuse::Io(e)) => return Message::response(req, status::INTERNAL, &e.to_string()),
        };
        let dir = self.lock().dir().to_path_buf();
        let got = Spool::receive(&dir, id, doc, self.conf.limits.job_bytes);
        let size = match got {
            Ok(n) => n,
            Err(e) => {
                self.lock().abandon(id);
                return match e {
                    Refuse::TooLarge => Message::response(req, status::TOO_LARGE, &say("the document is too large", "เอกสารใหญ่เกินที่ตั้งไว้")),
                    Refuse::Full => Message::response(req, status::BUSY, ""),
                    Refuse::Io(e) => Message::response(req, status::INTERNAL, &say(&format!("the disk refused: {e}"), &format!("เขียนลงดิสก์ไม่ได้: {e}"))),
                };
            }
        };
        let user = who.map(String::from).or_else(|| text("requesting-user-name")).unwrap_or_else(|| "anonymous".into());
        let name = text("job-name").or_else(|| text("document-name")).unwrap_or_else(|| "untitled".into());
        let mut job = Job::new(id, &q.name, &user, &name, &format, size, spool::now());
        job.signed = who.is_some();
        // the person's choices (copies, sides, media...) go to the printer as they came
        let chosen = Message { version: (2, 0), code: 0, request_id: 0, groups: vec![(ipp::JOB, req.group(ipp::JOB).cloned().unwrap_or_default())], data: Vec::new() };
        let mut sp = self.lock();
        if let Err(e) = sp.commit(job.clone(), &chosen.to_bytes()) {
            sp.abandon(id);
            return Message::response(req, status::INTERNAL, &e.to_string());
        }
        drop(sp);
        self.wake.notify_all();
        let mut r = Message::response(req, status::OK, "");
        let want = ["job-id", "job-uri", "job-state", "job-state-reasons"].map(String::from).to_vec();
        r.groups.push((ipp::JOB, job_attrs(&job, base, &want, self.uptime())));
        r
    }

    fn printer_attributes(&self, req: &Message, q: &Queue, base: &str) -> Message {
        let p = self.printer(&q.name);
        let (accepting, queued) = {
            let s = self.lock();
            (s.accepting(), s.jobs().iter().filter(|j| j.queue == q.name && !j.state.finished()).count())
        };
        // with a sign-in asked, the printer is only ipps's: its address and how it is reached say so
        let gate = !self.conf.allow.is_empty();
        let base = if gate { base.replacen("ipp://", "ipps://", 1) } else { base.to_string() };
        let tls = base.starts_with("ipps://");
        let uri = format!("{base}/printers/{}", q.name);
        let title = if q.title.is_empty() { q.name.clone() } else { q.title.clone() };
        // the real printer's state, or "stopped, offline" when it did not answer
        let (state, reasons) = if p.reachable {
            (p.get("printer-state").and_then(|a| a.int()).unwrap_or(3), p.get("printer-state-reasons").map(|a| a.text()).unwrap_or_else(|| vec!["none".into()]))
        } else {
            (5, vec!["offline-report".into()])
        };
        let reasons: Vec<&str> = reasons.iter().map(String::as_str).collect();
        let formats = p.formats();
        let mut formats: Vec<&str> = formats.iter().map(String::as_str).collect();
        if !formats.contains(&"application/octet-stream") {
            formats.push("application/octet-stream");
        }
        let ours = vec![
            Attr::new(ipp::URI, "printer-uri-supported", uri.as_bytes()),
            Attr::new(ipp::KEYWORD, "uri-security-supported", if tls { b"tls".as_slice() } else { b"none".as_slice() }),
            Attr::new(ipp::KEYWORD, "uri-authentication-supported", if gate { b"basic".as_slice() } else { b"none".as_slice() }),
            Attr::new(ipp::NAME, "printer-name", q.name.as_bytes()),
            Attr::new(ipp::TEXT, "printer-info", title.as_bytes()),
            Attr::new(ipp::TEXT, "printer-make-and-model", p.get("printer-make-and-model").and_then(|a| a.text().into_iter().next()).unwrap_or_else(|| title.clone()).as_bytes()),
            Attr::int_value(ipp::ENUM, "printer-state", state),
            Attr::set(ipp::KEYWORD, "printer-state-reasons", &reasons),
            Attr::set(ipp::KEYWORD, "ipp-versions-supported", &["1.1", "2.0"]),
            Attr { name: "operations-supported".into(), values: [ipp::PRINT_JOB, ipp::VALIDATE_JOB, ipp::CANCEL_JOB, ipp::GET_JOB_ATTRIBUTES, ipp::GET_JOBS, ipp::GET_PRINTER_ATTRIBUTES].iter().map(|o| (ipp::ENUM, (*o as i32).to_be_bytes().to_vec())).collect() },
            Attr::new(ipp::CHARSET, "charset-configured", b"utf-8"),
            Attr::set(ipp::CHARSET, "charset-supported", &["utf-8", "us-ascii"]),
            Attr::new(ipp::LANGUAGE, "natural-language-configured", b"th"),
            Attr::set(ipp::LANGUAGE, "generated-natural-language-supported", &["th", "en"]),
            Attr::new(ipp::MIME, "document-format-default", b"application/octet-stream"),
            Attr::set(ipp::MIME, "document-format-supported", &formats),
            Attr::boolean("printer-is-accepting-jobs", accepting),
            Attr::int_value(ipp::INTEGER, "queued-job-count", queued as i32),
            Attr::new(ipp::KEYWORD, "pdl-override-supported", b"not-attempted"),
            Attr::int_value(ipp::INTEGER, "printer-up-time", self.uptime()),
            Attr::set(ipp::KEYWORD, "compression-supported", &["none"]),
            Attr::set(ipp::KEYWORD, "which-jobs-supported", &["completed", "not-completed"]),
            Attr::boolean("multiple-document-jobs-supported", false),
        ];
        let mut all: Vec<Attr> = p.attrs.iter().filter(|a| !ours.iter().any(|o| o.name == a.name) && !a.name.starts_with("printer-uri") && a.name != "uri-security-supported" && a.name != "uri-authentication-supported" && a.name != "printer-more-info" && a.name != "printer-supply-info-uri" && a.name != "printer-icons").cloned().collect();
        all.extend(ours);
        let want = requested(req);
        let all_of = want.is_empty() || want.iter().any(|w| matches!(w.as_str(), "all" | "printer-description" | "job-template" | "media-col-database"));
        if !all_of {
            all.retain(|a| want.contains(&a.name));
        }
        let mut r = Message::response(req, status::OK, "");
        r.groups.push((ipp::PRINTER, all));
        r
    }

    fn get_jobs(&self, req: &Message, queue: Option<&Queue>, base: &str, signed: Option<&str>) -> Message {
        let which = req.op_attr("which-jobs").and_then(|a| a.text().into_iter().next()).unwrap_or_else(|| "not-completed".into());
        if which != "completed" && which != "not-completed" {
            return Message::response(req, 0x040B, "which-jobs: completed or not-completed");
        }
        let limit = req.op_attr("limit").and_then(|a| a.int()).filter(|l| *l > 0).map_or(usize::MAX, |l| l as usize);
        let mine = req.op_attr("my-jobs").and_then(|a| a.values.first()).is_some_and(|(_, v)| v.first() == Some(&1));
        let who = signed.map(String::from).unwrap_or_else(|| spool::one_line(&req.op_attr("requesting-user-name").and_then(|a| a.text().into_iter().next()).unwrap_or_default(), 255));
        let mut want = requested(req);
        if want.is_empty() {
            want = vec!["job-uri".into(), "job-id".into()];
        }
        let s = self.lock();
        let mut r = Message::response(req, status::OK, "");
        // newest first for finished jobs, oldest first for the queue (as printers list them)
        let mut jobs: Vec<&Job> = s.jobs().iter().filter(|j| queue.is_none_or(|q| q.name == j.queue) && j.state.finished() == (which == "completed") && (!mine || j.user == who)).collect();
        if which == "completed" {
            jobs.reverse();
        }
        for j in jobs.into_iter().take(limit) {
            r.groups.push((ipp::JOB, job_attrs(j, base, &want, self.uptime())));
        }
        r
    }

    /// What this server shares, for phaid to announce by DNS-SD (blueprint 10.2, พม2): one printer a
    /// line, `NAME<TAB>TITLE<TAB>FORMATS<TAB>COLOR<TAB>DUPLEX<TAB>SIGN-IN` (T: ipps with a sign-in,
    /// พม3), in the spool's `announce`
    /// (written only when it changed).
    pub fn announce(&self) {
        // held to the end: two at once write the same file beside it, and one put the other's half-written one in place
        let printers = self.printers.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = String::new();
        for q in &self.conf.queues {
            let p = printers.get(&q.name).cloned().unwrap_or_default();
            let mut formats = p.formats();
            if formats.is_empty() {
                formats.push("application/octet-stream".into());
            }
            let color = p.get("color-supported").and_then(|a| a.values.first()).is_some_and(|(_, v)| v.first() == Some(&1));
            let duplex = p.get("sides-supported").is_some_and(|a| a.text().iter().any(|s| s.starts_with("two-sided")));
            let title = spool::one_line(if q.title.is_empty() { &q.name } else { &q.title }, 120).replace('\t', " ");
            let secure = !self.conf.allow.is_empty();
            text += &format!("{}\t{}\t{}\t{}\t{}\t{}\n", q.name, title, formats.join(",").replace('\t', " "), if color { "T" } else { "F" }, if duplex { "T" } else { "F" }, if secure { "T" } else { "F" });
        }
        let path = self.conf.spool.join("announce");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            let _ = spool::write_atomic(&path, text.as_bytes());
        }
    }

    /// Asks the real printer what it is now and keeps the answer (on disk too).
    pub fn refresh(&self, q: &Queue) -> bool {
        let mut m = Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, &q.uri);
        m.op(Attr::new(ipp::NAME, "requesting-user-name", b"phai-print")).op(Attr::set(ipp::KEYWORD, "requested-attributes", &["all", "media-col-database"]));
        let got = crate::send(&q.uri, &m).ok().filter(|r| r.ok());
        let mut printers = self.printers.lock().unwrap_or_else(|e| e.into_inner());
        let p = printers.entry(q.name.clone()).or_default();
        p.asked = spool::now();
        match got {
            Some(r) => {
                p.attrs = r.group(ipp::PRINTER).cloned().unwrap_or_default();
                p.reachable = true;
                let keep = Message { version: (2, 0), code: 0, request_id: 0, groups: vec![(ipp::PRINTER, p.attrs.clone())], data: Vec::new() };
                let _ = spool::write_atomic(&self.conf.spool.join(format!("{}.printer", q.name)), &keep.to_bytes());
                drop(printers);
                self.announce();
                true
            }
            None => {
                p.reachable = false;
                false
            }
        }
    }

    /// Takes connections on `listener` for ever, each in a thread of its own (at most 32).
    pub fn serve(self: &Arc<Server>, listener: TcpListener) {
        for c in listener.incoming() {
            let Ok(mut c) = c else { continue };
            if self.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                self.connections.fetch_sub(1, Ordering::SeqCst);
                let _ = phai_http::Response::text(503, "busy\n").with("Retry-After", "5").write_to(&mut c, spool::now(), false);
                continue;
            }
            let s = Arc::clone(self);
            std::thread::spawn(move || {
                let _ = s.connection(c);
                s.connections.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }

    fn connection(&self, c: TcpStream) -> io::Result<()> {
        c.set_write_timeout(Some(Duration::from_secs(60)))?;
        // ipps on the same port (RFC 7472): a TLS handshake's first byte is 22 (RFC 8446 5.1), an
        // HTTP request's a letter
        c.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut first = [0u8; 1];
        let n = c.peek(&mut first)?;
        c.set_read_timeout(Some(Duration::from_secs(60)))?;
        if n == 1 && first[0] == 0x16 {
            // no certificate yet (phaid makes it when the role is turned on): no TLS to offer
            let Some(cfg) = self.tls_config() else { return Ok(()) };
            let raw = c.try_clone()?;
            // บร4: a machine of the office shows its certificate when asked; one that is not good
            // (revoked, another authority's, out of date) ends the connection. The list is read at
            // each such connection, so a revocation holds from the next one
            let r = match phai_tls::Tls::accept_asking(c, &cfg) {
                Ok(t) if !t.certificates.is_empty() => match machine_ok(&self.conf, &t.certificates) {
                    Ok(name) => {
                        eprintln!("phai-print: ipps: the machine {name}");
                        self.exchange(t, true, false)
                    }
                    Err((code, why)) => {
                        eprintln!("phai-print: ipps: a machine's certificate refused: {why}");
                        t.refuse(code);
                        Ok(())
                    }
                },
                Ok(t) => self.exchange(t, true, false),
                Err(_) => Ok(()),
            };
            let _ = raw.shutdown(Shutdown::Both);
            return r;
        }
        // the administrator's token is taken from this machine itself only
        let local = c.peer_addr().is_ok_and(|a| a.ip().is_loopback() || a.ip().to_canonical().is_loopback());
        self.exchange(c, false, local)
    }

    /// ipps's settings: the role's certificate and key, read again when the certificate changed;
    /// `None` while there is none (or it does not match its key, being made).
    fn tls_config(&self) -> Option<Arc<phai_tls::server::ServerConfig>> {
        let changed = std::fs::metadata(&self.conf.cert).and_then(|m| m.modified()).ok()?;
        let mut t = self.tls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((when, cfg)) = t.as_ref() {
            if *when == changed {
                return Some(Arc::clone(cfg));
            }
        }
        match load_tls(&self.conf) {
            Ok(cfg) => {
                let cfg = Arc::new(cfg);
                *t = Some((changed, Arc::clone(&cfg)));
                Some(cfg)
            }
            Err(e) => {
                eprintln!("phai-print: ipps: {e}");
                t.as_ref().map(|(_, c)| Arc::clone(c))
            }
        }
    }

    /// One HTTP exchange on a plain or TLS connection.
    fn exchange<S: Read + Write>(&self, s: S, secure: bool, local: bool) -> io::Result<()> {
        // the head within 30 s whole (phai-http's certificate, limits: a sender a byte at a time is
        // cut); then the job's body streams under the per-read timeout and its size limits
        let mut r = BufReader::new(phai_http::Within::new(s, Duration::from_secs(30)));
        let answer = |r: &mut BufReader<phai_http::Within<S>>, res: phai_http::Response| res.write_to(r.get_mut(), spool::now(), false);
        let head = match phai_http::read_request_head(&mut r, &phai_http::Limits::default()) {
            Ok(Some(h)) => {
                r.get_mut().until = std::time::Instant::now() + Duration::from_secs(24 * 3600);
                h
            }
            Ok(None) => return Ok(()),
            Err(e) => {
                if let Some(res) = phai_http::error_response(&e) {
                    answer(&mut r, res)?;
                }
                return Ok(());
            }
        };
        if head.method == "GET" || head.method == "HEAD" {
            let list: Vec<String> = self.conf.queues.iter().map(|q| format!("/printers/{}  {}", q.name, q.title)).collect();
            return answer(&mut r, phai_http::Response::text(200, &format!("งานพิมพ์ไผ่ · Phai Print\n{}\n", list.join("\n"))));
        }
        if head.method != "POST" {
            return answer(&mut r, phai_http::Response::text(405, "POST application/ipp\n").with("Allow", "GET, HEAD, POST"));
        }
        if !head.header("content-type").is_some_and(|t| t.to_ascii_lowercase().starts_with("application/ipp")) {
            return answer(&mut r, phai_http::Response::text(400, "Content-Type: application/ipp\n"));
        }
        // who signs in: only inside TLS (a password sent on plain ipp is never looked at)
        let gate = !self.conf.allow.is_empty();
        let waits = head.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue"));
        let framing = match phai_http::request_framing(&head) {
            Ok(f) => f,
            Err(_) => return answer(&mut r, phai_http::Response::text(400, "bad framing\n")),
        };
        let mut who = None;
        let mut early = None;
        let admin = local && head.header("authorization").and_then(|a| a.strip_prefix("Bearer ")).zip(self.conf.admin_token.as_deref()).is_some_and(|(given, token)| same(given.trim().as_bytes(), token.as_bytes()));
        if gate && secure && head.header("authorization").is_some() {
            match crate::access::check(&self.conf.people, &self.conf.allow, head.header("authorization"), spool::now() / 86400) {
                Ok(p) => who = Some(p),
                Err(crate::access::Refused::NotAllowed(p)) => {
                    eprintln!("phai-print: {p} signed in but is in none of the groups that may print");
                    early = Some(phai_http::Response::text(403, "ไม่มีสิทธิ์พิมพ์ที่เครื่องพิมพ์นี้ · not allowed to print here\n"));
                }
                Err(_) => {
                    // a wrong guess costs a second: guessing passwords here is slow
                    std::thread::sleep(Duration::from_secs(1));
                    early = Some(unauthorized());
                }
            }
        }
        if let Some(res) = early {
            // a client waiting for 100 Continue sends no body; one that sends it at once has it
            // read and dropped (up to 4 MiB), so it reads the answer rather than a reset
            if !waits {
                let mut body: Box<dyn Read + '_> = match framing {
                    phai_http::Framing::Length(n) => Box::new((&mut r).take(n)),
                    phai_http::Framing::Chunked => Box::new(phai_http::Chunked::new(&mut r)),
                    _ => Box::new(io::empty()),
                };
                let _ = io::copy(&mut (&mut body).take(4 << 20), &mut io::sink());
            }
            return answer(&mut r, res);
        }
        // a client that waits for 100 Continue before a big body (Windows, CUPS) gets it at once,
        // unless it must sign in first: then its body is not wanted
        if waits && (!gate || who.is_some() || admin) {
            r.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let host = head.header("host").unwrap_or("localhost").to_string();
        let res = {
            let (mut body, expect): (Box<dyn Read + '_>, u64) = match framing {
                phai_http::Framing::Length(n) => (Box::new((&mut r).take(n)), n),
                phai_http::Framing::Chunked => (Box::new(phai_http::Chunked::new(&mut r)), 0),
                _ => return answer(&mut r, phai_http::Response::text(400, "an IPP request has a body\n")),
            };
            let Ok(req) = Message::read_head(&mut body, HeadLimits::default()) else {
                drop(body);
                return answer(&mut r, phai_http::Response::text(400, "not an IPP request\n"));
            };
            // the printer's description is anyone's; jobs are the signed-in people's
            let needs = gate && matches!(req.code, ipp::PRINT_JOB | ipp::VALIDATE_JOB | ipp::CANCEL_JOB | ipp::GET_JOBS | ipp::GET_JOB_ATTRIBUTES);
            let res = if needs && who.is_none() && !admin {
                Err(if secure {
                    unauthorized()
                } else {
                    // RFC 2817 4.2's answer: come again by TLS (ipps), where a password may be sent
                    phai_http::Response::text(426, "ใช้ ipps:// · use ipps://\n").with("Upgrade", "TLS/1.2, HTTP/1.1").with("Connection", "Upgrade")
                })
            } else {
                let base = format!("{}://{host}", if secure { "ipps" } else { "ipp" });
                Ok(self.handle_as(&head.path, &base, &req, &mut body, expect, who.as_deref(), admin))
            };
            // what the handler did not read (a refused document): up to 4 MiB is read and dropped,
            // so the sender gets the answer rather than a reset; past that the connection is closed
            let _ = io::copy(&mut body.take(4 << 20), &mut io::sink());
            res
        };
        match res {
            Ok(res) => answer(&mut r, phai_http::Response::new(200).with("Content-Type", "application/ipp").body(res.to_bytes())),
            Err(http) => answer(&mut r, http),
        }
    }

    /// The sender of one queue, for ever: the oldest waiting job to the printer, then the next.
    pub fn sender(self: &Arc<Server>, queue: usize) {
        let q = self.conf.queues[queue].clone();
        let mut fails = 0u32;
        loop {
            let job = {
                let mut s = self.lock();
                self.expire(&mut s, &q);
                s.next_pending(&q.name)
            };
            let Some(job) = job else {
                // idle: what the printer is (its ink, its paper) every 5 minutes
                let p = self.printer(&q.name);
                if spool::now() >= p.asked + 300 {
                    self.refresh(&q);
                }
                // a job that came in while the printer was being asked is not missed: the queue is
                // looked at again under the lock the waiting releases
                let sp = self.lock();
                if sp.next_pending(&q.name).is_none() {
                    let _ = self.wake.wait_timeout(sp, Duration::from_secs(60));
                }
                continue;
            };
            if !self.printer(&q.name).reachable || spool::now() >= self.printer(&q.name).asked + 60 {
                self.refresh(&q);
            }
            let _ = self.lock().set(job.id, |j| {
                j.state = State::Processing;
                j.tries += 1;
                j.reason = "job-printing".into();
            });
            match self.forward(&q, &job) {
                Sent::Taken(remote) => {
                    fails = 0;
                    let _ = self.lock().set(job.id, |j| j.remote = remote);
                    self.follow(&q, job.id, remote);
                }
                Sent::Later(why) => {
                    let _ = self.lock().set(job.id, |j| {
                        if j.state == State::Processing {
                            j.state = State::Pending;
                            j.reason = why;
                        }
                    });
                    self.pause(Duration::from_secs(backoff(fails)));
                    fails += 1;
                }
                Sent::Refused(why) => {
                    let _ = self.lock().set(job.id, |j| {
                        j.state = State::Aborted;
                        j.reason = why;
                    });
                }
            }
        }
    }

    /// Waits up to `d`, or until a job comes in or is canceled.
    fn pause(&self, d: Duration) {
        let s = self.lock();
        let _ = self.wake.wait_timeout(s, d);
    }

    /// Jobs that waited past `max_wait` are given up, and their senders told why.
    fn expire(&self, s: &mut Spool, q: &Queue) {
        let now = spool::now();
        let old: Vec<u32> = s.jobs().iter().filter(|j| j.queue == q.name && j.state == State::Pending && j.created + self.conf.max_wait < now).map(|j| j.id).collect();
        for id in old {
            let _ = s.set(id, |j| {
                j.state = State::Aborted;
                j.reason = "aborted-by-system: the printer did not take it in time".into();
            });
        }
    }

    /// Sends job `job` to the printer behind `q`, its document streamed from the disk.
    fn forward(&self, q: &Queue, job: &Job) -> Sent {
        let Some((host, path)) = crate::split_uri(&q.uri) else { return Sent::Refused("the printer's address is not usable".into()) };
        let mut m = Message::request(ipp::PRINT_JOB, job.id, &q.uri);
        m.op(Attr::new(ipp::NAME, "requesting-user-name", job.user.as_bytes())).op(Attr::new(ipp::NAME, "job-name", job.name.as_bytes())).op(Attr::new(ipp::MIME, "document-format", job.format.as_bytes()));
        let chosen = Message::parse(&self.lock().attrs(job.id)).ok().and_then(|c| c.group(ipp::JOB).cloned()).unwrap_or_default();
        if !chosen.is_empty() {
            m.groups.push((ipp::JOB, chosen));
        }
        let head = m.to_bytes();
        let doc = self.lock().doc_path(job.id);
        let Ok(mut f) = std::fs::File::open(&doc) else { return Sent::Refused("document-lost".into()) };
        let len = head.len() as u64 + job.size;
        let res = phai_http::send_from(&host, &path, &[("Content-Type", "application/ipp")], &head, &mut f, len, Duration::from_secs(120));
        let res = match res {
            Ok(r) => r,
            Err(e) => return Sent::Later(format!("printer-unreachable: {e:?}").chars().take(200).collect()),
        };
        if res.status != 200 {
            return Sent::Later(format!("printer-stopped: HTTP {}", res.status));
        }
        let Ok(a) = Message::parse(&res.body) else { return Sent::Later("printer-stopped: an answer that is not IPP".into()) };
        if a.ok() {
            return Sent::Taken(a.attr("job-id").and_then(|x| x.int()).unwrap_or(0));
        }
        let why = a.attr("status-message").and_then(|x| x.text().into_iter().next()).unwrap_or_default();
        match a.code {
            status::BUSY | status::NOT_ACCEPTING | status::TEMPORARY | 0x0502 => Sent::Later(format!("printer-stopped: 0x{:04x} {why}", a.code)),
            c => Sent::Refused(format!("the printer refused it: 0x{c:04x} {why}")),
        }
    }

    /// Follows the printer's job `remote` until it ends there; a cancel here cancels it there.
    fn follow(&self, q: &Queue, id: u32, remote: i32) {
        let mut lost_since: Option<u64> = None;
        loop {
            let ours = self.lock().get(id).map(|j| j.state);
            if ours != Some(State::Processing) {
                if ours == Some(State::Canceled) && remote > 0 {
                    let mut m = Message::request(ipp::CANCEL_JOB, id, &q.uri);
                    m.op(Attr::int_value(ipp::INTEGER, "job-id", remote)).op(Attr::new(ipp::NAME, "requesting-user-name", b"phai-print"));
                    let _ = crate::send(&q.uri, &m);
                }
                return;
            }
            let done = |state: State, why: &str| {
                let _ = self.lock().set(id, |j| {
                    if j.state == State::Processing {
                        j.state = state;
                        j.reason = why.into();
                    }
                });
            };
            if remote <= 0 {
                return done(State::Completed, "job-completed-successfully");
            }
            let mut m = Message::request(ipp::GET_JOB_ATTRIBUTES, id, &q.uri);
            m.op(Attr::int_value(ipp::INTEGER, "job-id", remote)).op(Attr::new(ipp::NAME, "requesting-user-name", b"phai-print")).op(Attr::set(ipp::KEYWORD, "requested-attributes", &["job-state", "job-state-reasons", "job-impressions-completed"]));
            match crate::send(&q.uri, &m) {
                Ok(r) if r.ok() => {
                    lost_since = None;
                    // who printed how many (พม3): the printer's count, written when it grows
                    if let Some(p) = r.attr("job-impressions-completed").and_then(|a| a.int()).filter(|p| *p > 0).map(|p| p as u32) {
                        let more = self.lock().get(id).is_some_and(|j| p > j.pages);
                        if more {
                            let _ = self.lock().set(id, |j| j.pages = j.pages.max(p));
                        }
                    }
                    let reasons = r.attr("job-state-reasons").map(|a| a.text().join(",")).unwrap_or_default();
                    match r.attr("job-state").and_then(|a| a.int()) {
                        Some(9) => return done(State::Completed, "job-completed-successfully"),
                        Some(7) => return done(State::Canceled, &format!("job-canceled-at-device {reasons}")),
                        Some(8) => return done(State::Aborted, &format!("job-aborted-at-device {reasons}")),
                        _ => {}
                    }
                }
                // a printer that keeps no jobs to ask about: it took the job, so it is done here
                Ok(_) => return done(State::Completed, "job-completed-successfully"),
                Err(_) => {
                    let since = *lost_since.get_or_insert(spool::now());
                    if spool::now() > since + 600 {
                        return done(State::Completed, "job-completed-with-warnings: the printer stopped answering after it took the job");
                    }
                }
            }
            self.pause(Duration::from_secs(3));
        }
    }
}

enum Sent {
    Taken(i32),
    Later(String),
    Refused(String),
}

/// Equal, in a time that does not say where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// 401 asking for a sign-in by Basic (RFC 7617; UTF-8 names and passwords).
fn unauthorized() -> phai_http::Response {
    phai_http::Response::text(401, "ลงชื่อเข้าใช้ด้วยบัญชีของสำนักงาน · sign in with your office account\n").with("WWW-Authenticate", "Basic realm=\"Phai Print\", charset=\"UTF-8\"")
}

/// A machine's certificate shown on ipps (บร4), judged against the office's authority and its
/// revocation list beside it (`ca.crl`, made by phaid): its name, or why not. A list that is there
/// but not readable is a refusal, never a pass.
/// The alert sent with a refusal: 44 certificate_revoked, 45 certificate_expired, 48 unknown_ca,
/// else 42 bad_certificate (RFC 8446 6.2).
pub(crate) fn machine_ok(conf: &Config, chain: &[Vec<u8>]) -> Result<String, (u8, String)> {
    use phai_tls::cert::Problem;
    let ca = std::fs::read(&conf.ca).ok().and_then(|d| phai_tls::cert::Cert::parse(&d)).ok_or((48, "no office authority here".to_string()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let judge = |ca: phai_tls::cert::Cert, crl_file: std::path::PathBuf| -> Result<String, (u8, String)> {
        let crl = match std::fs::read(&crl_file) {
            Ok(d) => Some(phai_tls::cert::Crl::parse(&d).ok_or_else(|| (42, format!("{}: not a revocation list", crl_file.display())))?),
            Err(_) => None,
        };
        phai_tls::cert::check_client(chain, &[ca], crl.as_ref(), now).map(|(c, _)| c.dns_names.join(",")).map_err(|p| {
            let code = match p {
                Problem::Revoked => 44,
                Problem::Expired | Problem::NotYetValid => 45,
                Problem::Untrusted => 48,
                _ => 42,
            };
            (code, format!("{p:?}"))
        })
    };
    match judge(ca, conf.ca.with_file_name("ca.crl")) {
        // บร5ข: while the office moves to a new authority, a machine's certificate from the old one
        // (ca-old.der beside it, judged by its own list ca-old.crl) is still good until it is retired
        Err((48, why)) => match std::fs::read(conf.ca.with_file_name("ca-old.der")).ok().and_then(|d| phai_tls::cert::Cert::parse(&d)) {
            Some(old) => judge(old, conf.ca.with_file_name("ca-old.crl")),
            None => Err((48, why)),
        },
        r => r,
    }
}

/// ipps's certificate and key as phaid wrote them (the authority's after, if there is one).
fn load_tls(conf: &Config) -> Result<phai_tls::server::ServerConfig, String> {
    let (cp, kp) = (conf.cert.display(), conf.key.display());
    let cert = std::fs::read(&conf.cert).map_err(|e| format!("{cp}: {e}"))?;
    let key = std::fs::read(&conf.key).map_err(|e| format!("{kp}: {e}"))?;
    let key = <[u8; 32]>::try_from(key.as_slice()).map_err(|_| format!("{kp}: not a P-256 key"))?;
    let c = phai_tls::cert::Cert::parse(&cert).ok_or_else(|| format!("{cp}: not a certificate"))?;
    let public = phai_crypto::p256::public_key(&key).ok_or_else(|| format!("{kp}: not a P-256 key"))?;
    if !matches!(&c.key, phai_tls::cert::Key::P256(k) if k[..] == public[..]) {
        return Err(format!("{cp} and {kp} do not match (being made?)"));
    }
    let mut chain = vec![cert];
    if let Ok(ca) = std::fs::read(&conf.ca) {
        chain.push(ca);
    }
    Ok(phai_tls::server::ServerConfig { chain, key, alpn: Vec::new() })
}

/// requested-attributes of a request (RFC 8011 4.2.5.1), empty when it names none.
fn requested(req: &Message) -> Vec<String> {
    req.op_attr("requested-attributes").map(|a| a.text()).unwrap_or_default()
}

/// A job's attributes for Get-Jobs and Get-Job-Attributes (RFC 8011 5.3), those `want` names
/// (`all` for every one).
pub fn job_attrs(j: &Job, base: &str, want: &[String], uptime: i32) -> Vec<Attr> {
    let reason = match j.state {
        State::Pending if j.reason.starts_with("printer-") => "printer-stopped",
        State::Pending => "job-queued",
        State::Processing => "job-printing",
        State::Completed => "job-completed-successfully",
        State::Canceled => "job-canceled-by-user",
        State::Aborted => "aborted-by-system",
    };
    let all = vec![
        Attr::int_value(ipp::INTEGER, "job-id", j.id as i32),
        Attr::new(ipp::URI, "job-uri", format!("{base}/jobs/{}", j.id).as_bytes()),
        Attr::new(ipp::URI, "job-printer-uri", format!("{base}/printers/{}", j.queue).as_bytes()),
        Attr::int_value(ipp::ENUM, "job-state", j.state.ipp()),
        Attr::new(ipp::KEYWORD, "job-state-reasons", reason.as_bytes()),
        Attr::new(ipp::TEXT, "job-state-message", j.reason.as_bytes()),
        Attr::new(ipp::NAME, "job-name", j.name.as_bytes()),
        Attr::new(ipp::NAME, "job-originating-user-name", j.user.as_bytes()),
        Attr::new(ipp::MIME, "document-format", j.format.as_bytes()),
        Attr::int_value(ipp::INTEGER, "job-k-octets", j.size.div_ceil(1024).min(i32::MAX as u64) as i32),
        Attr::int_value(ipp::INTEGER, "time-at-creation", j.created.min(i32::MAX as u64) as i32),
        if j.done > 0 { Attr::int_value(ipp::INTEGER, "time-at-completed", j.done.min(i32::MAX as u64) as i32) } else { Attr::new(ipp::NO_VALUE, "time-at-completed", b"") },
        Attr::int_value(ipp::INTEGER, "job-printer-up-time", uptime),
        Attr::int_value(ipp::INTEGER, "job-impressions-completed", j.pages.min(i32::MAX as u32) as i32),
    ];
    if want.iter().any(|w| w == "all" || w == "job-description" || w == "job-status") {
        return all;
    }
    all.into_iter().filter(|a| want.contains(&a.name)).collect()
}

/// Reads the config and runs: one sender per queue and the listener.
pub fn run(mut conf: Config) -> io::Result<()> {
    let listener = TcpListener::bind(&conf.listen)?;
    if conf.find {
        for q in found_queues(&conf.queues) {
            println!("phai-print: sharing {} ({}), found on the network", q.name, q.uri);
            conf.queues.push(q);
        }
    }
    if conf.queues.is_empty() {
        println!("phai-print: no printer to share yet (none in {CONFIG}, none found on the network)");
    }
    become_own_user(&conf)?;
    conf.admin_token = admin_token(&conf.spool);
    let server = Server::new(conf)?;
    server.announce();
    for i in 0..server.conf.queues.len() {
        let s = Arc::clone(&server);
        std::thread::spawn(move || s.sender(i));
    }
    server.serve(listener);
    Ok(())
}

/// A new administrator's token in the spool's `admin-token` (0600, phai-print's; root reads it),
/// from the kernel's random numbers; none when there are none (then no one is the administrator).
fn admin_token(spool: &std::path::Path) -> Option<String> {
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).ok()?;
    let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let path = spool.join("admin-token");
    spool::write_atomic(&path, t.as_bytes()).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).ok()?;
    }
    Some(t)
}

/// A queue's name made from a printer's name: a-z, 0-9 and `-`, at most 32, not one of `taken`.
pub fn queue_name_for(printer: &str, taken: &[String]) -> String {
    let mut n = String::new();
    for c in printer.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            n.push(c);
        } else if !n.ends_with('-') && !n.is_empty() {
            n.push('-');
        }
    }
    let mut n: String = n.trim_end_matches('-').chars().take(28).collect::<String>().trim_end_matches('-').to_string();
    if n.is_empty() {
        n = "printer".into();
    }
    let mut out = n.clone();
    let mut k = 2;
    while taken.contains(&out) {
        out = format!("{n}-{k}");
        k += 1;
    }
    out
}

/// The IPP printers on the LAN not yet shared, as queues; a print server's own queues (a path
/// `/printers/...`, this one's or another Phai Server's) are never shared again.
#[cfg(unix)]
fn found_queues(have: &[Queue]) -> Vec<Queue> {
    let found = crate::printers::find(Duration::from_secs(3)).unwrap_or_default();
    let mut taken: Vec<String> = have.iter().map(|q| q.name.clone()).collect();
    let mut out = Vec::new();
    for p in found {
        if p.uri.contains("/printers/") || p.uri.starts_with("ipps://") || have.iter().any(|q| q.uri == p.uri) || out.iter().any(|q: &Queue| q.uri == p.uri) {
            continue;
        }
        let name = queue_name_for(&p.name, &taken);
        taken.push(name.clone());
        out.push(Queue { name, title: p.name.clone(), uri: p.uri.clone() });
    }
    out
}

#[cfg(not(unix))]
fn found_queues(_: &[Queue]) -> Vec<Queue> {
    Vec::new()
}

/// Started as root (for port 631): the role's own user `phai-print` from here on, with no
/// capability, before any thread; the spool becomes its. Not root: served as whoever started it.
#[cfg(target_os = "linux")]
fn become_own_user(conf: &Config) -> io::Result<()> {
    let root = std::fs::read_to_string("/proc/self/status").ok().and_then(|t| t.lines().find(|l| l.starts_with("Uid:")).map(|l| l.split_whitespace().nth(2) == Some("0"))).unwrap_or(false);
    if !root {
        return Ok(());
    }
    let spool = conf.spool.to_string_lossy().into_owned();
    let who = phai_sys::account::system_user(USER, &spool).map_err(io::Error::other)?;
    phai_sys::account::own_dir(&spool, who, 0o750)?;
    // with a sign-in asked, the group shadow is kept: passwords and closed accounts are read there
    let groups: Vec<u32> = if conf.allow.is_empty() { Vec::new() } else { group_id("shadow").into_iter().collect() };
    phai_sys::account::drop_to_with_groups(who, &[], &groups).map_err(|e| io::Error::other(format!("could not become {USER}: {e}; not serving")))?;
    println!("phai-print: port bound; running as {USER} ({}:{}) with no capabilities", who.0, who.1);
    Ok(())
}

#[cfg(target_os = "linux")]
fn group_id(name: &str) -> Option<u32> {
    std::fs::read_to_string("/etc/group").ok()?.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 2 && f[0] == name).then(|| f[2].parse().ok())?
    })
}

#[cfg(not(target_os = "linux"))]
fn become_own_user(_: &Config) -> io::Result<()> {
    Ok(())
}

/// The print role's own user.
pub const USER: &str = "phai-print";

