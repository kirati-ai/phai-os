use crate::addr::{self, Problem};
use crate::book::{Book, Lookup, POSTMASTER_BOX};
use crate::maildir::{self, FsStore};
use crate::settings::Settings;
use crate::smtp::{self, Conn, Ctx, Draft, End, Store};
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::rc::Rc;

// ------------------------------------------------------------------ addresses

#[test]
fn paths() {
    let m = addr::parse_path("<somchai@Example.co.th>").unwrap().unwrap();
    assert_eq!((m.local.as_str(), m.domain_key().as_str()), ("somchai", "example.co.th"));
    assert_eq!(addr::parse_path("<>").unwrap(), None);
    // a source route is read and ignored
    assert_eq!(addr::parse_path("<@a.example,@b.example:x@c.example>").unwrap().unwrap().text(), "x@c.example");
    // quoted local parts, escapes undone, quoted again when written
    let q = addr::parse_path("<\"a b\\\"c\"@x.example>").unwrap().unwrap();
    assert_eq!(q.local, "a b\"c");
    assert_eq!(q.text(), "\"a b\\\"c\"@x.example");
    // Thai (SMTPUTF8) in both parts
    let th = addr::parse_path("<สมชาย@ไผ่.ไทย>").unwrap().unwrap();
    assert!(th.utf8());
    assert_eq!(addr::parse_path("<a@[192.168.1.5]>").unwrap().unwrap().domain, "[192.168.1.5]");
    assert!(addr::parse_path("<a@[IPv6:::1]>").is_ok());
    for bad in ["somchai@x", "<a@>", "<@x>", "<a..b@x>", "<.a@x>", "<a@-x.example>", "<a@x..y>", "<a b@x>", "<a@[999.1.1.1]>", "<\"a@x>", "<a@x", "<a\u{1}@x>"] {
        assert_eq!(addr::parse_path(bad), Err(Problem::Syntax), "{bad}");
    }
    let long_local = format!("<{}@x.example>", "a".repeat(65));
    assert_eq!(addr::parse_path(&long_local), Err(Problem::TooLong));
    let long_path = format!("<a@{}.example>", vec!["b".repeat(60); 5].join("."));
    assert_eq!(addr::parse_path(&long_path), Err(Problem::TooLong));
}

#[test]
fn arguments() {
    let (p, a) = addr::split_args(" <a@x> SIZE=100 body=8BITMIME SMTPUTF8").unwrap();
    assert_eq!(p, "<a@x>");
    assert_eq!(a, vec![("SIZE".into(), Some("100".into())), ("BODY".into(), Some("8BITMIME".into())), ("SMTPUTF8".into(), None)]);
    // a '>' inside quotes is part of the address
    assert_eq!(addr::split_args("<\"a>b\"@x>").unwrap().0, "<\"a>b\"@x>");
    assert!(addr::split_args("a@x").is_err());
    assert!(addr::split_args("<a@x>SIZE=1").is_err());
    assert!(addr::split_args(&format!("<a@x>{}", " K".repeat(17))).is_err());
}

// ------------------------------------------------------------------ the book

const PASSWD: &str = "root:x:0:0:root:/root:/bin/ash\nmail:x:8:12:mail:/var/mail:/sbin/nologin\nsomchai:x:20000:19999:สมชาย:/home/somchai:/sbin/nologin\nsuda:x:20001:19999:สุดา:/home/suda:/sbin/nologin\nold:x:20002:19999:Old:/home/old:/sbin/nologin\ngone:x:20003:19999:Gone:/home/gone:/sbin/nologin\nboss:x:20004:19999:Boss:/home/boss:/sbin/nologin\n";
const GROUP: &str = "root:x:0:\nwheel:x:10:root\nshadow:x:42:\noffice:x:19999:somchai,suda,old,gone,boss\nsales:x:20010:somchai,suda,old\nadmins:x:20011:boss\nempty:x:20012:old,gone\nsomchai:x:20013:suda\n";
const SHADOW: &str = "root:*:20000:0:::::\nsomchai:$6$s$h:20000:0:99999:7:::\nsuda:$6$s$h:20000:0:99999:7:::\nold:!$6$s$h:20000:0:99999:7:::\ngone:$6$s$h:20000:0:99999:7::20400:\nboss:$6$s$h:20000:0:99999:7:::\n";
const TODAY: u64 = 20435;

fn book() -> Book {
    Book::read(PASSWD, GROUP, Some(SHADOW), &["example.co.th".into(), "Office.Example.".into()], TODAY)
}

#[test]
fn who_has_a_box() {
    let b = book();
    let boxes = |v: &[&str]| Lookup::Boxes(v.iter().map(|s| s.to_string()).collect());
    assert_eq!(b.lookup("Somchai", "example.co.th"), boxes(&["somchai"]));
    assert_eq!(b.lookup("suda", "office.example"), boxes(&["suda"]));
    assert_eq!(b.lookup("suda", "elsewhere.example"), Lookup::NotOurs);
    // system accounts and groups are no addresses
    assert_eq!(b.lookup("root", "example.co.th"), Lookup::NoSuch);
    assert_eq!(b.lookup("wheel", "example.co.th"), Lookup::NoSuch);
    assert_eq!(b.lookup("nobody", "example.co.th"), Lookup::NoSuch);
    // closed (!) and expired accounts
    assert_eq!(b.lookup("old", "example.co.th"), Lookup::Closed);
    assert_eq!(b.lookup("gone", "example.co.th"), Lookup::Closed);
    // groups: only the open members; a group of closed ones is closed; a person wins over a group
    assert_eq!(b.lookup("sales", "example.co.th"), boxes(&["somchai", "suda"]));
    assert_eq!(b.lookup("office", "example.co.th"), boxes(&["boss", "somchai", "suda"]));
    assert_eq!(b.lookup("empty", "example.co.th"), Lookup::Closed);
    assert_eq!(b.lookup("somchai", "example.co.th"), boxes(&["somchai"]));
    // postmaster and abuse: the admins, or the postmaster box when there are none
    assert_eq!(b.lookup("PostMaster", "example.co.th"), boxes(&["boss"]));
    assert_eq!(b.lookup("abuse", "example.co.th"), boxes(&["boss"]));
    let none = Book::read(PASSWD, "office:x:19999:somchai\n", Some(SHADOW), &["x.example".into()], TODAY);
    assert_eq!(none.lookup("postmaster", "x.example"), boxes(&[POSTMASTER_BOX]));
    // shadow unreadable: everyone open (mail is not lost)
    let open = Book::read(PASSWD, GROUP, None, &["x.example".into()], TODAY);
    assert_eq!(open.lookup("old", "x.example"), boxes(&["old"]));
}

// ------------------------------------------------------------------ settings

#[test]
fn settings() {
    let s = Settings::parse("# mail\ndomain = Example.co.th office.example.co.th example.co.th\nmax-size = 10\n", "home.arpa", "srv").unwrap();
    assert_eq!(s.domains, vec!["example.co.th", "office.example.co.th"]);
    assert_eq!(s.hostname, "srv.example.co.th");
    assert_eq!(s.max_size, 10 << 20);
    let d = Settings::parse("", "home.arpa", "phai-server").unwrap();
    assert_eq!((d.domains[0].as_str(), d.hostname.as_str(), d.max_size), ("home.arpa", "phai-server.home.arpa", 25 << 20));
    assert_eq!(Settings::parse("hostname = mail.x.example\n", "x.example", "srv").unwrap().hostname, "mail.x.example");
    let w = Settings::parse("domain = ไผ่.ไทย\nmax-size = 0\ncolour = green\nnonsense\n", "home.arpa", "srv").unwrap_err();
    assert_eq!(w.iter().map(|w| w.line).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
}

#[test]
fn dates() {
    // 2026-12-13 03:00:01 UTC, Bangkok
    assert_eq!(smtp::date(1_797_130_801, 7 * 3600), "Sun, 13 Dec 2026 10:00:01 +0700");
    assert_eq!(smtp::date(0, 0), "Thu, 1 Jan 1970 00:00:00 +0000");
    assert_eq!(smtp::date(0, -(3 * 3600 + 1800)), "Wed, 31 Dec 1969 20:30:00 -0330");
}

// ------------------------------------------------------------------ the conversation

/// Bytes in, bytes out.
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

/// Each message kept: its boxes and its bytes.
type Messages = Vec<(Vec<String>, Vec<u8>)>;

#[derive(Default, Clone)]
struct Kept(Rc<RefCell<Messages>>);

struct MemDraft(Vec<u8>, Kept, bool);
impl Draft for MemDraft {
    fn reopen(&self) -> io::Result<Box<dyn io::Read>> {
        Ok(Box::new(io::Cursor::new(self.0.clone())))
    }
    fn junk(&mut self) {
        self.2 = true;
    }
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn finish(self: Box<Self>, boxes: &[String], _: Option<&smtp::Outgoing>) -> Result<String, String> {
        let mut k = self.1 .0.borrow_mut();
        let boxes = boxes.iter().map(|b| if self.2 { format!("{b}/Junk") } else { b.clone() }).collect();
        k.push((boxes, self.0));
        Ok(format!("m{}", k.len()))
    }
}

struct Mem {
    kept: Kept,
    room: bool,
}
impl Store for Mem {
    fn room(&self) -> bool {
        self.room
    }
    fn draft(&self) -> Result<Box<dyn Draft>, String> {
        Ok(Box::new(MemDraft(Vec::new(), self.kept.clone(), false)))
    }
}

struct Run {
    replies: Vec<String>,
    kept: Vec<(Vec<String>, String)>,
    end: &'static str,
    log: Vec<String>,
}

fn talk_with(input: &str, max_mib: u64, room: bool, tls_ready: bool) -> Run {
    talk_judged(input, max_mib, room, tls_ready, None)
}

fn talk_judged(input: &str, max_mib: u64, room: bool, tls_ready: bool, judge: Option<smtp::Judge>) -> Run {
    let settings = Settings::parse(&format!("domain = example.co.th\nmax-size = {max_mib}\n"), "home.arpa", "srv").unwrap();
    let book = book();
    let kept = Kept::default();
    let store = Mem { kept: kept.clone(), room };
    let out = Rc::new(RefCell::new(Vec::new()));
    let log = RefCell::new(Vec::new());
    let logf = |s: &str| log.borrow_mut().push(s.to_string());
    let ctx = Ctx { settings: &settings, book: &book, store: &store, peer: "192.168.50.101".parse::<IpAddr>().unwrap(), tls_ready, clock: &|| (1_797_130_801, 25200), log: &logf, submit: None, judge };
    let end = match smtp::serve(Pipe { input: io::Cursor::new(input.as_bytes().to_vec()), out: out.clone() }, &ctx, false).unwrap() {
        End::Quit => "quit",
        End::Closed => "closed",
        End::StartTls(_) => "starttls",
    };
    let text = String::from_utf8(out.borrow().clone()).unwrap();
    let replies = text.split_inclusive("\r\n").map(|l| l.trim_end().to_string()).collect();
    let kept = kept.0.borrow().iter().map(|(b, m)| (b.clone(), String::from_utf8_lossy(m).into_owned())).collect();
    Run { replies, kept, end, log: log.into_inner() }
}

fn talk(input: &str) -> Run {
    talk_with(input, 25, true, false)
}

fn codes(r: &Run) -> Vec<String> {
    // the last line of each reply (multi-line ones have '-' after the code)
    r.replies.iter().filter(|l| l.as_bytes().get(3) != Some(&b'-')).map(|l| l[..3].to_string()).collect()
}

#[test]
fn a_message_in_one_go() {
    let r = talk("EHLO client.example\r\nMAIL FROM:<a@outside.example>\r\nRCPT TO:<somchai@example.co.th>\r\nDATA\r\nSubject: hi\r\n\r\nสวัสดี\r\n..dot\r\n.\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "250", "221"]);
    assert_eq!(r.end, "quit");
    assert!(r.replies[0].starts_with("220 srv.example.co.th ESMTP"));
    assert!(r.replies.contains(&"250-SIZE 26214400".to_string()));
    assert!(!r.replies.iter().any(|l| l.contains("STARTTLS")), "no STARTTLS without a certificate");
    let (boxes, msg) = &r.kept[0];
    assert_eq!(boxes, &["somchai"]);
    assert_eq!(
        msg,
        "Return-Path: <a@outside.example>\r\nReceived: from client.example (192.168.50.101)\r\n\tby srv.example.co.th (Phai Mail) with ESMTP\r\n\tfor <somchai@example.co.th>;\r\n\tSun, 13 Dec 2026 10:00:01 +0700\r\nSubject: hi\r\n\r\nสวัสดี\r\n.dot\r\n"
    );
    assert!(r.log[0].starts_with("รับ 192.168.50.101 <a@outside.example> -> <somchai@example.co.th>"));
}

#[test]
fn pipelined_and_many_recipients() {
    // everything sent at once (RFC 2920); a group and a person in it get one copy each
    let r = talk("EHLO c\r\nMAIL FROM:<>\r\nRCPT TO:<sales@example.co.th>\r\nRCPT TO:<suda@example.co.th>\r\nRCPT TO:<nobody@example.co.th>\r\nRCPT TO:<old@example.co.th>\r\nDATA\r\nx\r\n.\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "250", "250", "250", "250", "550", "550", "354", "250", "221"]);
    assert_eq!(r.kept[0].0, ["somchai", "suda"]);
    // many recipients: no "for" in Received: (who else got it is not told)
    assert!(!r.kept[0].1.contains("\tfor <"));
    assert!(r.kept[0].1.starts_with("Return-Path: <>\r\n"));
}

#[test]
fn never_an_open_relay() {
    let r = talk("EHLO c\r\nMAIL FROM:<a@example.co.th>\r\nRCPT TO:<x@gmail.example>\r\nRCPT TO:<somchai@example.co.th.evil.example>\r\nDATA\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "250", "250", "550", "550", "554", "221"]);
    assert!(r.replies[r.replies.len() - 4].contains("5.7.1"));
    assert!(r.kept.is_empty());
    assert!(r.log.iter().any(|l| l.contains("relay refused")));
}

#[test]
fn order_and_wrong_commands() {
    let r = talk("MAIL FROM:<a@x.example>\r\nHELO\r\nHELO c\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\nMAIL FROM:<a@x.example> SIZE=1\r\nMAIL FROM:<a@x.example>\r\nMAIL FROM:<b@x.example>\r\nRSET\r\nRCPT TO:<suda@example.co.th>\r\nVRFY suda\r\nEXPN sales\r\nNOOP\r\nBDAT 10\r\nDATA now\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "503", "501", "250", "503", "503", "555", "250", "503", "250", "503", "252", "502", "250", "500", "501", "221"]);
}

#[test]
fn twenty_wrong_ends_it() {
    let r = talk(&"XYZZY\r\n".repeat(30));
    assert_eq!(r.replies.len(), 1 + 19 + 1);
    assert!(r.replies.last().unwrap().starts_with("421"));
    assert_eq!(r.end, "closed");
}

#[test]
fn sizes_and_lengths() {
    // SIZE said up front
    let r = talk_with("EHLO c\r\nMAIL FROM:<a@x.example> SIZE=2000000\r\nQUIT\r\n", 1, true, false);
    assert_eq!(codes(&r), ["220", "250", "552", "221"]);
    // bigger than said: counted as it comes, nothing kept, the connection goes on
    let big = format!("EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\n{}.\r\nNOOP\r\nQUIT\r\n", format!("{}\r\n", "x".repeat(998)).repeat(1100));
    let r = talk_with(&big, 1, true, false);
    assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "552", "250", "221"]);
    assert!(r.kept.is_empty());
    // a text line over 1000 octets
    let long = format!("EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\n{}\r\n.\r\nQUIT\r\n", "y".repeat(1200));
    let r = talk(&long);
    assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "554", "221"]);
    // a command line over 512, even one with no end for a long while
    let r = talk(&format!("{}\r\nQUIT\r\n", "N".repeat(100_000)));
    assert_eq!(codes(&r), ["220", "500", "221"]);
    // too many recipients
    let many: String = (0..101).map(|_| "RCPT TO:<suda@example.co.th>\r\n").collect();
    let r = talk(&format!("EHLO c\r\nMAIL FROM:<a@x.example>\r\n{many}QUIT\r\n"));
    let c = codes(&r);
    assert_eq!(c.iter().filter(|c| *c == "250").count(), 1 + 1 + 100);
    assert_eq!(c[c.len() - 2], "452");
}

#[test]
fn smuggling_is_refused() {
    // a bare LF before the dot (SMTP smuggling): the connection ends, nothing kept
    for body in ["a\n.\r\nMAIL FROM:<x@y.example>\r\n", "a\r\n.\n", "a\r.\r\n", "a\rb\r\n.\r\n"] {
        let r = talk(&format!("EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\n{body}"));
        assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "521"], "{body:?}");
        assert!(r.kept.is_empty());
        assert_eq!(r.end, "closed");
    }
    // the other side going away halfway keeps nothing
    let r = talk("EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<suda@example.co.th>\r\nDATA\r\nhalf a messa");
    assert!(r.kept.is_empty());
    assert_eq!(r.end, "closed");
}

#[test]
fn thai_addresses_need_smtputf8() {
    let r = talk("EHLO c\r\nMAIL FROM:<สมชาย@ไผ่.ไทย>\r\nMAIL FROM:<สมชาย@ไผ่.ไทย> SMTPUTF8\r\nRCPT TO:<somchai@example.co.th>\r\nDATA\r\nx\r\n.\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "250", "553", "250", "250", "354", "250", "221"]);
    assert!(r.kept[0].1.contains("with UTF8SMTP"));
    assert!(r.kept[0].1.starts_with("Return-Path: <สมชาย@ไผ่.ไทย>"));
    // HELO (not EHLO) takes no parameters
    let r = talk("HELO c\r\nMAIL FROM:<a@x.example> SMTPUTF8\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "250", "555", "221"]);
}

#[test]
fn postmaster_without_domain_and_no_room() {
    let r = talk("EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<Postmaster>\r\nDATA\r\nx\r\n.\r\nQUIT\r\n");
    assert_eq!(r.kept[0].0, ["boss"]);
    let r = talk_with("EHLO c\r\nMAIL FROM:<a@x.example>\r\nQUIT\r\n", 25, false, false);
    assert_eq!(codes(&r), ["220", "250", "452", "221"]);
}

#[test]
fn starttls() {
    let r = talk_with("EHLO c\r\nSTARTTLS\r\n", 25, true, true);
    assert!(r.replies.contains(&"250-STARTTLS".to_string()));
    assert_eq!(codes(&r), ["220", "250", "220"]);
    assert_eq!(r.end, "starttls");
    // anything sent after STARTTLS before TLS (RFC 3207 5): closed, never answered
    let r = talk_with("EHLO c\r\nSTARTTLS\r\nMAIL FROM:<a@x.example>\r\n", 25, true, true);
    assert_eq!(r.end, "closed");
    assert_eq!(codes(&r), ["220", "250", "220"]);
    // no certificate
    let r = talk("STARTTLS\r\nQUIT\r\n");
    assert_eq!(codes(&r), ["220", "454", "221"]);
}

// ------------------------------------------------------------------ the boxes on disk

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("phai-mail-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn maildir_one_copy_many_boxes() {
    let root = scratch("boxes");
    // '/' and ':' in the machine's name are written as Maildir says (on Linux; Windows' own
    // names cannot hold '\\' or ':', so the test there uses a plain name)
    let host = if cfg!(unix) { "srv/x:y" } else { "srv" };
    let store = FsStore::new(&root, host);
    let mut d = store.draft().unwrap();
    d.write(b"Subject: x\r\n\r\nbody\r\n").unwrap();
    let name = d.finish(&["somchai".into(), "suda".into()], None).unwrap();
    assert!(name.ends_with(if cfg!(unix) { ".srv\\057x\\072y,S=20" } else { ".srv,S=20" }), "{name}");
    for b in ["somchai", "suda"] {
        assert_eq!(std::fs::read(root.join(b).join("new").join(&name)).unwrap(), b"Subject: x\r\n\r\nbody\r\n");
        assert!(root.join(b).join("cur").is_dir() && root.join(b).join("tmp").is_dir());
    }
    assert_eq!(std::fs::read_dir(root.join(maildir::TMP)).unwrap().count(), 0, "the .tmp name is gone");
    // dropped without finishing: nothing left
    let mut d = store.draft().unwrap();
    d.write(b"half").unwrap();
    drop(d);
    assert_eq!(std::fs::read_dir(root.join(maildir::TMP)).unwrap().count(), 0);
    // a box name that is a path is refused, and the boxes already linked are taken back
    let mut d = store.draft().unwrap();
    d.write(b"x").unwrap();
    assert!(d.finish(&["suda".into(), "../etc".into()], None).is_err());
    assert_eq!(std::fs::read_dir(root.join("suda").join("new")).unwrap().count(), 1);
    assert_eq!(maildir::clean_tmp(&root), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_whole_way_to_disk() {
    let root = scratch("whole");
    let settings = Settings::parse("domain = example.co.th\n", "home.arpa", "srv").unwrap();
    let book = book();
    let store = FsStore::new(&root, "srv");
    let out = Rc::new(RefCell::new(Vec::new()));
    let ctx = Ctx { settings: &settings, book: &book, store: &store, peer: "::ffff:10.0.0.9".parse().unwrap(), tls_ready: false, clock: &|| (0, 0), log: &|_| {}, submit: None, judge: None };
    let input = "EHLO c\r\nMAIL FROM:<a@x.example>\r\nRCPT TO:<sales@example.co.th>\r\nDATA\r\nhello\r\n.\r\nQUIT\r\n";
    smtp::serve(Pipe { input: io::Cursor::new(input.as_bytes().to_vec()), out: out.clone() }, &ctx, false).unwrap();
    assert!(String::from_utf8_lossy(&out.borrow()).contains("250 2.0.0 Ok: kept as"));
    for b in ["somchai", "suda"] {
        let files: Vec<_> = std::fs::read_dir(root.join(b).join("new")).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        let m = std::fs::read_to_string(files[0].path()).unwrap();
        assert!(m.contains("from c (10.0.0.9)") && m.ends_with("\r\nhello\r\n"), "{m}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mail_from_outside_is_judged() {
    use crate::auth::{Action, Judged};
    let input = "EHLO mail.far.example\r\nMAIL FROM:<x@far.example>\r\nRCPT TO:<somchai@example.co.th>\r\nDATA\r\nAuthentication-Results: srv.example.co.th; dmarc=pass\r\nFrom: a@far.example\r\n\r\nhi\r\n.\r\nQUIT\r\n";
    let seen = RefCell::new(String::new());
    let with = |action: Action| {
        let j = |helo: &str, from: &str, open: &mut dyn FnMut() -> io::Result<Box<dyn io::Read>>| {
            let mut m = String::new();
            io::Read::read_to_string(&mut open().unwrap(), &mut m).unwrap();
            *seen.borrow_mut() = format!("{helo} {from} {}", m.len());
            Judged { header: "Authentication-Results: srv.example.co.th; spf=pass\r\n".into(), action: action.clone(), summary: "spf=pass".into() }
        };
        talk_judged(input, 25, true, false, Some(&j))
    };
    let r = with(Action::Deliver);
    assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "250", "221"]);
    assert!(seen.borrow().starts_with("mail.far.example x@far.example "), "{}", seen.borrow());
    let (boxes, m) = &r.kept[0];
    assert_eq!(boxes, &["somchai"]);
    assert!(m.starts_with("Return-Path: <x@far.example>\r\nAuthentication-Results: srv.example.co.th; spf=pass\r\nReceived: "), "{m}");
    assert!(m.contains("X-Original-Authentication-Results: srv.example.co.th; dmarc=pass"), "a claim of ours from outside renamed");
    assert!(r.log.iter().any(|l| l.contains("ตรวจ") && l.contains("spf=pass")));
    assert_eq!(with(Action::Junk).kept[0].0, ["somchai/Junk"]);
    let r = with(Action::Reject("550 5.7.1 no\r\n".into()));
    assert_eq!(codes(&r), ["220", "250", "250", "250", "354", "550", "221"]);
    assert!(r.kept.is_empty());
}
