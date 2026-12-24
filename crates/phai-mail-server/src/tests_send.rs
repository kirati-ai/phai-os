//! ม3: submission, the client, the queue, notifications, DNS answers (docs/mail.md ม3).

use crate::book::Book;
use crate::client::{Caps, Client, Outcome};
use crate::dsn;
use crate::maildir::FsStore;
use crate::outbound::{self, After, Net, Work};
use crate::queue::{self, Entry, State};
use crate::resolve::{self, Mx};
use crate::settings::Settings;
use crate::smtp::{self, Conn, Ctx, Draft, End, Outgoing, Store, Submit};
use phai_discover::dns::{Data, Message, Name, Record};
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const PASSWD: &str = "somchai:x:20001:19999:สมชาย:/home/somchai:/sbin/nologin\nsuda:x:20002:19999:สุดา:/home/suda:/sbin/nologin\n";
const GROUP: &str = "office:x:19999:somchai,suda\nsales:x:20010:somchai\n";

fn book(domains: &[String]) -> Book {
    Book::read(PASSWD, GROUP, None, domains, 20435)
}

struct Pipe {
    input: io::Cursor<Vec<u8>>,
    out: Rc<RefCell<Vec<u8>>>,
}
impl Read for Pipe {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.input.read(b)
    }
}
impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.out.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Conn for Pipe {}

type Kept = Rc<RefCell<Vec<(Vec<String>, Vec<String>, String)>>>;

struct MemDraft(Vec<u8>, Kept);
impl Draft for MemDraft {
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn finish(self: Box<Self>, boxes: &[String], out: Option<&Outgoing>) -> Result<String, String> {
        let mut k = self.1.borrow_mut();
        k.push((boxes.to_vec(), out.map(|o| o.to.clone()).unwrap_or_default(), String::from_utf8_lossy(&self.0).into_owned()));
        Ok(format!("m{}", k.len()))
    }
}
struct Mem(Kept);
impl Store for Mem {
    fn room(&self) -> bool {
        true
    }
    fn draft(&self) -> Result<Box<dyn Draft>, String> {
        Ok(Box::new(MemDraft(Vec::new(), self.0.clone())))
    }
}

struct Said {
    text: String,
    kept: Vec<(Vec<String>, Vec<String>, String)>,
    end: &'static str,
}

fn submit(input: &str, peer: &str, send_out: bool, tls: bool) -> Said {
    let conf = format!("domain = example.co.th\nsend-out = {}\n", if send_out { "yes" } else { "no" });
    let settings = Settings::parse(&conf, "home.arpa", "srv").unwrap();
    let book = book(&settings.domains);
    let kept: Kept = Rc::default();
    let store = Mem(kept.clone());
    let out = Rc::new(RefCell::new(Vec::new()));
    let fails = RefCell::new(0);
    let failed = || {
        *fails.borrow_mut() += 1;
        *fails.borrow() >= 3
    };
    let pw = |login: &str, p: &str| !login.is_empty() && p == "Pai-1234";
    let sub = Submit { password_ok: &pw, failed: &failed, logged_in: &|| {} };
    let ctx = Ctx { settings: &settings, book: &book, store: &store, peer: peer.parse::<IpAddr>().unwrap(), tls_ready: false, clock: &|| (1_797_130_801, 25200), log: &|_| {}, submit: Some(sub), judge: None };
    let end = match smtp::serve(Pipe { input: io::Cursor::new(input.as_bytes().to_vec()), out: out.clone() }, &ctx, tls).unwrap() {
        End::Quit => "quit",
        End::Closed => "closed",
        End::StartTls(_) => "starttls",
    };
    let text = String::from_utf8_lossy(&out.borrow()).into_owned();
    let kept = kept.borrow().clone();
    Said { text, kept, end }
}

fn has(s: &Said, line: &str) {
    assert!(s.text.lines().any(|l| l.starts_with(line)), "no {line:?} in:\n{}", s.text);
}

// base64 of "\0somchai\0Pai-1234"
const PLAIN: &str = "AHNvbWNoYWkAUGFpLTEyMzQ=";

#[test]
fn submission_needs_tls_and_a_login() {
    // from another machine, no TLS: no AUTH offered, AUTH refused, MAIL refused
    let s = submit("EHLO pc\r\nAUTH PLAIN AHNvbWNoYWkAUGFpLTEyMzQ=\r\nMAIL FROM:<somchai@example.co.th>\r\nQUIT\r\n", "192.168.1.20", true, false);
    assert!(!s.text.contains("AUTH PLAIN LOGIN"), "{}", s.text);
    has(&s, "538 5.7.11");
    has(&s, "530 5.7.0");
    // in TLS: offered and taken
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nQUIT\r\n"), "192.168.1.20", true, true);
    has(&s, "250-AUTH PLAIN LOGIN");
    has(&s, "235 2.7.0");
    // AUTH LOGIN, step by step; wrong three times: shut out
    let s = submit("EHLO pc\r\nAUTH LOGIN\r\nc29tY2hhaQ==\r\nUGFpLTEyMzQ=\r\nQUIT\r\n", "127.0.0.1", true, false);
    assert!(s.text.contains("334 VXNlcm5hbWU6\r\n334 UGFzc3dvcmQ6\r\n235 2.7.0"), "{}", s.text);
    let s = submit("EHLO pc\r\nAUTH PLAIN AHNvbWNoYWkAeA==\r\nAUTH PLAIN AHNvbWNoYWkAeA==\r\nAUTH PLAIN AHNvbWNoYWkAeA==\r\nAUTH PLAIN AHNvbWNoYWkAeA==\r\n", "127.0.0.1", true, false);
    assert_eq!(s.text.matches("535 5.7.8").count(), 2);
    has(&s, "421 4.7.0");
    assert_eq!(s.end, "closed");
    // port 25 has no AUTH
    let settings = Settings::parse("domain = example.co.th\n", "home.arpa", "srv").unwrap();
    let _ = settings;
}

#[test]
fn sending_as_oneself_and_out() {
    let msg = "Subject: hi\r\n\r\nสวัสดี\r\n.\r\n";
    // as someone else: refused; as a group one is in: taken
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<suda@example.co.th>\r\nMAIL FROM:<sales@example.co.th>\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\n{msg}QUIT\r\n"), "127.0.0.1", false, false);
    has(&s, "553 5.7.1");
    has(&s, "250 2.0.0 Ok: kept");
    // the program left out Date and Message-ID: added; ESMTPA in Received
    let (boxes, out, m) = &s.kept[0];
    assert_eq!(boxes, &vec!["suda".to_string()]);
    assert!(out.is_empty());
    assert!(m.contains("with ESMTPA") && m.contains("\r\nDate: Sun, 13 Dec 2026") && m.contains("\r\nMessage-ID: <1797130801."), "{m}");
    assert!(m.find("Message-ID").unwrap() < m.find("\r\n\r\nสวัสดี").unwrap());
    // out of the office, with send-out off: refused at RCPT
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<somchai@example.co.th>\r\nRCPT TO:<friend@gmail.example>\r\nQUIT\r\n"), "127.0.0.1", false, false);
    has(&s, "550 5.7.1 Sending out of the office is turned off");
    // on: queued, local ones into boxes at the same time; a Date given is kept
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<somchai@example.co.th>\r\nRCPT TO:<friend@gmail.example>\r\nRCPT TO:<suda@example.co.th>\r\nRCPT TO:<x@other.example>\r\nDATA\r\nDate: Mon, 1 Jan 2026 00:00:00 +0000\r\nSubject: out\r\n\r\nbody\r\n.\r\nQUIT\r\n"), "127.0.0.1", true, false);
    has(&s, "250 2.1.5 Ok, it will be sent out");
    let (boxes, out, m) = &s.kept[0];
    assert_eq!(boxes, &vec!["suda".to_string()]);
    assert_eq!(out, &vec!["friend@gmail.example".to_string(), "x@other.example".to_string()]);
    assert_eq!(m.matches("Date:").count(), 1);
    // port 25 stays closed to relaying even with send-out on
    let settings = Settings::parse("domain = example.co.th\nsend-out = yes\n", "home.arpa", "srv").unwrap();
    let book = book(&settings.domains);
    let kept: Kept = Rc::default();
    let store = Mem(kept);
    let out = Rc::new(RefCell::new(Vec::new()));
    let ctx = Ctx { settings: &settings, book: &book, store: &store, peer: "127.0.0.1".parse().unwrap(), tls_ready: false, clock: &|| (0, 0), log: &|_| {}, submit: None, judge: None };
    let input = format!("EHLO x\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<a@b.example>\r\nRCPT TO:<friend@gmail.example>\r\nQUIT\r\n");
    smtp::serve(Pipe { input: io::Cursor::new(input.into_bytes()), out: out.clone() }, &ctx, false).unwrap();
    let t = String::from_utf8_lossy(&out.borrow()).into_owned();
    assert!(t.contains("502 5.5.1 AUTH is on the submission ports") && t.contains("550 5.7.1 Relaying not allowed"), "{t}");
}

// ------------------------------------------------------------------ the client

/// A server's side given in advance; what the client wrote kept.
struct Scripted {
    replies: io::Cursor<Vec<u8>>,
    wrote: Rc<RefCell<Vec<u8>>>,
}
impl Read for Scripted {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.replies.read(b)
    }
}
impl Write for Scripted {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.wrote.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn scripted(replies: &str) -> (Client<Scripted>, Rc<RefCell<Vec<u8>>>) {
    let wrote = Rc::new(RefCell::new(Vec::new()));
    (Client::new(Scripted { replies: io::Cursor::new(replies.as_bytes().to_vec()), wrote: wrote.clone() }), wrote)
}

#[test]
fn the_client_sends() {
    let (mut c, wrote) = scripted("220 mx ESMTP\r\n250-mx\r\n250-SIZE 1000\r\n250-8BITMIME\r\n250 PIPELINING\r\n250 ok\r\n250 ok\r\n550 5.1.1 no such user\r\n354 go\r\n250 2.0.0 queued as X\r\n");
    assert_eq!(c.reply().unwrap().code, 220);
    let (_, caps) = c.hello("srv.example.co.th").unwrap();
    assert_eq!(caps, Caps { starttls: false, eight_bit: true, utf8: false, size: Some(1000), pipelining: true });
    let msg = "Subject: x\r\n\r\n.hidden dot\r\nสวัสดี\r\n";
    let out = c.transfer(&caps, "somchai@example.co.th", &["a@x.example".into(), "b@x.example".into()], &mut msg.as_bytes(), msg.len() as u64, true).unwrap();
    assert_eq!(out[0], Outcome::Sent("250 2.0.0 queued as X".into()));
    assert!(matches!(&out[1], Outcome::Never(t, 550) if t.contains("5.1.1")));
    let w = String::from_utf8_lossy(&wrote.borrow()).into_owned();
    assert!(w.contains(&format!("MAIL FROM:<somchai@example.co.th> SIZE={} BODY=8BITMIME\r\n", msg.len())), "{w}");
    assert!(w.contains("\r\n..hidden dot\r\nสวัสดี\r\n.\r\n"), "dot-stuffed:\n{w}");
    // too big, Thai address without SMTPUTF8, a temporary refusal
    let (mut c, _) = scripted("");
    let caps = Caps { size: Some(10), ..Caps::default() };
    assert!(matches!(&c.transfer(&caps, "a@b", &["c@d".into()], &mut &b"x"[..], 100, false).unwrap()[0], Outcome::Never(_, 552)));
    assert!(matches!(&c.transfer(&Caps::default(), "a@b", &["สมชาย@d".into()], &mut &b"x"[..], 1, false).unwrap()[0], Outcome::Never(t, 0) if t.contains("SMTPUTF8")));
    let (mut c, _) = scripted("451 4.7.1 greylisted, try later\r\n250 reset\r\n");
    assert!(matches!(&c.transfer(&Caps::default(), "a@b", &["c@d".into()], &mut &b"x"[..], 1, false).unwrap()[0], Outcome::Later(_, 451)));
    // a server that never ends a reply, or says nonsense
    let (mut c, _) = scripted(&"250-x\r\n".repeat(200));
    assert!(c.reply().is_err());
    let (mut c, _) = scripted("hello there\r\n");
    assert!(c.reply().is_err());
}

// ------------------------------------------------------------------ the queue and notifications

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phai-mail-send-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn queue_entries() {
    let mut e = Entry::new("1797130801.M1P2Q3.srv", "somchai@example.co.th", &["a@x.example".into(), "b@y.example".into()], 1_000_000);
    e.to[1].state = State::Failed;
    e.to[1].said = "550 5.1.1 no\nsuch".into();
    let back = Entry::parse(&e.id, &e.text(), 1_000_000).unwrap();
    assert_eq!(back.to[1].said, "550 5.1.1 no such");
    assert_eq!(back.to[0].state, State::Waiting);
    // the clock moved back a year: due now, not in a year
    let mut far = e.clone();
    far.next = 1_000_000 + 365 * 86400;
    assert_eq!(Entry::parse(&e.id, &far.text(), 1_000_000).unwrap().next, 1_000_000);
    assert!(Entry::parse("x", "phai-queue 1\nfrom a@b\nto lost c@d\n", 0).is_none());
    assert_eq!((queue::wait_after(1), queue::wait_after(50)), (300, 4 * 3600));
    // on disk: a broken envelope put aside, a message alone cleared after a day only
    let root = scratch("queue");
    let msg = root.join("m");
    std::fs::write(&msg, "Subject: x\r\n\r\ny\r\n").unwrap();
    queue::add(&root, &msg, "q1", "somchai@example.co.th", &["a@x.example".into()], 5).unwrap();
    assert_eq!(queue::ids(&root), vec!["q1".to_string()]);
    std::fs::write(queue::dir(&root).join("q1.env"), "garbage").unwrap();
    assert!(queue::load(&root, "q1", 5).is_none());
    assert!(queue::dir(&root).join("q1.env.bad").exists());
    assert!(queue::ids(&root).is_empty() && queue::message_path(&root, "q1").exists());
    assert!(queue::add(&root, &msg, "../q2", "a@b", &["c@d".into()], 5).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

struct FakeNet {
    answers: RefCell<Vec<(String, Vec<Outcome>)>>,
    asked: RefCell<Vec<(String, Vec<String>)>>,
}
impl Net for FakeNet {
    fn deliver(&self, domain: &str, _from: &str, rcpts: &[String], message: &Path) -> Vec<Outcome> {
        assert!(message.exists());
        self.asked.borrow_mut().push((domain.to_string(), rcpts.to_vec()));
        let a = self.answers.borrow();
        a.iter().find(|(d, _)| d == domain).map(|(_, o)| o.clone()).unwrap_or_else(|| vec![Outcome::Later("421 busy".into(), 421); rcpts.len()])
    }
}

fn inbox(root: &Path, login: &str) -> Vec<String> {
    std::fs::read_dir(root.join(login).join("new")).map(|rd| rd.flatten().map(|f| std::fs::read_to_string(f.path()).unwrap()).collect()).unwrap_or_default()
}

#[test]
fn going_out_and_telling_the_sender() {
    let root = scratch("out");
    let settings = Settings::parse("domain = example.co.th\nsend-out = yes\n", "home.arpa", "srv").unwrap();
    let book = book(&settings.domains);
    let store = FsStore::new(&root, "srv");
    // submitted: two domains, three people
    let mut d = store.draft().unwrap();
    d.write(b"From: somchai@example.co.th\r\nSubject: =?UTF-8?B?4Lij4Liy4Lii4LiH4Liy4LiZ?=\r\n\r\nsecret body\r\n").unwrap();
    let out = Outgoing { from: "somchai@example.co.th".into(), to: vec!["a@x.example".into(), "b@x.example".into(), "c@y.example".into()] };
    let id = d.finish(&[], Some(&out)).unwrap();
    let ids = queue::ids(&root);
    assert_eq!(ids, vec![id.clone()]);
    let net = FakeNet {
        answers: RefCell::new(vec![("x.example".into(), vec![Outcome::Sent("250 ok".into()), Outcome::Never("550 5.1.1 no such user".into(), 550)])]),
        asked: RefCell::default(),
    };
    let lines = RefCell::new(Vec::new());
    let log = |l: &str| lines.borrow_mut().push(l.to_string());
    let t0 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let w = |now| Work { root: &root, settings: &settings, book: &book, store: &store, now, offset: 25200, log: &log };
    // first try: x.example takes a, refuses b; y.example busy
    let r = outbound::work(&w(t0), &id, &net, false);
    assert_eq!(r, After::Waiting(t0 + 300));
    assert_eq!(net.asked.borrow().len(), 2, "one try per domain");
    let told = inbox(&root, "somchai");
    assert_eq!(told.len(), 1, "the sender told of b at once");
    let m = &told[0];
    assert!(m.starts_with("Return-Path: <>\r\n") && m.contains("multipart/report; report-type=delivery-status"), "{m}");
    assert!(m.contains("Final-Recipient: rfc822; b@x.example\r\nAction: failed\r\nStatus: 5.1.1\r\nDiagnostic-Code: smtp; 550 5.1.1 no such user"), "{m}");
    assert!(!m.contains("a@x.example\r\nAction") && m.contains("Subject: =?UTF-8?B?4Lij"), "the original's header, not the others");
    assert!(!m.contains("secret body"), "never the original's body");
    // not due yet: nothing asked
    assert_eq!(outbound::work(&w(t0 + 60), &id, &net, false), After::Waiting(t0 + 300));
    assert_eq!(net.asked.borrow().len(), 2);
    // four hours later still busy: told once that it is late
    outbound::work(&w(t0 + 4 * 3600 + 1), &id, &net, true);
    outbound::work(&w(t0 + 5 * 3600), &id, &net, true);
    let told = inbox(&root, "somchai");
    assert_eq!(told.len(), 2, "one late notice only");
    assert!(told.iter().any(|m| m.contains("Action: delayed\r\nStatus: 4.4.7") && m.contains("Will-Retry-Until")));
    // five days: given up, told, removed
    assert_eq!(outbound::work(&w(t0 + 5 * 86400 + 1), &id, &net, true), After::Finished);
    let told = inbox(&root, "somchai");
    assert_eq!(told.len(), 3);
    assert!(told.iter().any(|m| m.contains("Final-Recipient: rfc822; c@y.example\r\nAction: failed\r\nStatus: 5.4.7")), "{told:?}");
    assert!(queue::ids(&root).is_empty() && !queue::message_path(&root, &id).exists());
    assert!(lines.borrow().iter().any(|l| l.contains("ส่งออก") && l.contains("<a@x.example>")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn send_out_turned_off_holds_the_queue() {
    let root = scratch("off");
    let settings = Settings::parse("domain = example.co.th\nsend-out = no\n", "home.arpa", "srv").unwrap();
    let book = book(&settings.domains);
    let store = FsStore::new(&root, "srv");
    let mut d = store.draft().unwrap();
    d.write(b"Subject: x\r\n\r\ny\r\n").unwrap();
    let id = d.finish(&[], Some(&Outgoing { from: "sales@example.co.th".into(), to: vec!["a@x.example".into()] })).unwrap();
    let net = FakeNet { answers: RefCell::default(), asked: RefCell::default() };
    let w = |now| Work { root: &root, settings: &settings, book: &book, store: &store, now, offset: 0, log: &|_| {} };
    let t0 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert!(matches!(outbound::work(&w(t0), &id, &net, true), After::Waiting(_)));
    assert!(net.asked.borrow().is_empty(), "nothing goes out while it is off");
    assert_eq!(outbound::work(&w(t0 + 6 * 86400), &id, &net, true), After::Finished);
    // sent as the group: its members are told
    assert!(inbox(&root, "somchai").iter().any(|m| m.contains("send-out = no")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn notification_status_codes() {
    let f = [dsn::Failed { addr: "a@x", said: "450 4.2.0 mailbox busy", code: 450 }, dsn::Failed { addr: "b@x", said: "could not connect", code: 0 }];
    let r = dsn::Report { host: "srv", sender: "s@example.co.th", delayed: false, failed: &f, header: b"Subject: x\r\n", arrived: 0, now: 100, offset: 0, token: "t" };
    let m = String::from_utf8(dsn::build(&r)).unwrap();
    assert!(m.contains("Status: 5.2.0") && m.contains("Status: 5.4.7"), "{m}");
    assert!(m.lines().all(|l| l.len() <= 998));
    assert_eq!(dsn::header_of(b"A: 1\r\nB: 2\r\n\r\nbody"), b"A: 1\r\nB: 2\r\n");
}

// ------------------------------------------------------------------ DNS

#[test]
fn where_mail_goes() {
    assert_eq!(resolve::nameservers("# x\nnameserver 10.0.2.3\nnameserver fe80::1%eth0\nsearch home.arpa\nnameserver 1.1.1.1\nnameserver 8.8.8.8\n").len(), 3);
    let rec = |p: u16, h: &str| Record { name: Name::new("x.example"), flush: false, ttl: 60, data: Data::Mx { preference: p, exchange: Name::new(h) } };
    let m = Message { flags: 0x8180, answers: vec![rec(20, "b.x.example"), rec(10, "A.x.example"), rec(30, "b.x.example")], ..Message::default() };
    assert_eq!(resolve::mx_from(&m, "x.example"), Mx::Hosts(vec!["a.x.example".into(), "b.x.example".into()]));
    let null = Message { flags: 0x8180, answers: vec![rec(0, ".")], ..Message::default() };
    assert_eq!(resolve::mx_from(&null, "x.example"), Mx::NoMail);
    assert_eq!(resolve::mx_from(&Message { flags: 0x8183, ..Message::default() }, "x.example"), Mx::NoDomain);
    assert_eq!(resolve::mx_from(&Message { flags: 0x8180, ..Message::default() }, "x.example"), Mx::Hosts(vec!["x.example".into()]));
    let many = Message { flags: 0x8180, answers: (0..300).map(|i| rec(i, &format!("h{i}.x.example"))).collect(), ..Message::default() };
    assert!(matches!(resolve::mx_from(&many, "x.example"), Mx::Hosts(h) if h.len() == 10));
    let a = Message { flags: 0x8180, answers: vec![Record { name: Name::new("h"), flush: false, ttl: 1, data: Data::A("127.0.0.1".parse().unwrap()) }, Record { name: Name::new("h"), flush: false, ttl: 1, data: Data::A("203.0.113.5".parse().unwrap()) }], ..Message::default() };
    assert_eq!(resolve::addresses_from(&a, "h"), vec!["203.0.113.5".parse::<IpAddr>().unwrap()]);
    // an address for a name the question did not ask for is not taken (a forged extra record)
    assert_eq!(resolve::addresses_from(&a, "other"), Vec::<IpAddr>::new());
    assert_eq!(resolve::addresses(&[], "localhost"), Vec::<IpAddr>::new(), "a name's loopback is left out");
    assert_eq!(resolve::addresses(&[], "[192.0.2.1]"), vec!["192.0.2.1".parse::<IpAddr>().unwrap()]);
}

/// The one rule of names (docs/name-rules.md): whose box a letter goes to, who signs in, and as whom they send.
#[test]
fn a_name_is_read_by_the_one_rule() {
    let id = 20077;
    let b = Book::read(&format!("kirati:x:{id}:{id}::/home/kirati:/bin/sh\n"), "", None, &["example.co.th".into()], 1);
    for (given, is) in phai_sys::login::TRICKS {
        let boxes = is.map_or(crate::book::Lookup::NoSuch, |n| crate::book::Lookup::Boxes(vec![n.to_string()]));
        assert_eq!(b.lookup(given, "example.co.th"), boxes, "{given:?}");
        assert_eq!(b.login(given).as_deref(), *is, "{given:?}");
        assert_eq!(b.login(&format!("{given}@Example.CO.TH")).as_deref(), *is, "{given:?}");
        assert_eq!(b.login(&format!("{given}@other.example")), None, "{given:?}");
    }
    // `may_send_as`: the K of the kelvin sign is not somchai's own address, nor is a long s
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<SomChai@example.co.th>\r\nQUIT\r\n"), "127.0.0.1", false, false);
    has(&s, "250 2.1.0");
    let s = submit(&format!("EHLO pc\r\nAUTH PLAIN {PLAIN}\r\nMAIL FROM:<\u{17f}omchai@example.co.th> SMTPUTF8\r\nQUIT\r\n"), "127.0.0.1", false, false);
    assert!(!s.text.contains("250 2.1.0"), "{}", s.text);
}
