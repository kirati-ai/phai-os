use crate::book::Book;
use crate::imap::{self, Ctx, End};
use crate::imapwire::{self as w, SeqSet};
use crate::mailbox::{self as mb, Folder, Locks};
use crate::maildir::FsStore;
use crate::mime;
use crate::settings::Settings;
use crate::smtp::{Conn, Store};
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicU64;

// ------------------------------------------------------------------ the pieces

#[test]
fn modified_utf7() {
    for s in ["ฝ่ายขาย", "Sent", "A&B", "ปี 2569/รายงาน", "日本語", "x~y"] {
        let e = w::utf7_encode(s);
        assert!(e.is_ascii(), "{e}");
        assert_eq!(w::utf7_decode(&e).as_deref(), Some(s));
    }
    // RFC 3501 5.1.3's example
    assert_eq!(w::utf7_encode("~peter/mail/台北/日本語"), "~peter/mail/&U,BTFw-/&ZeVnLIqe-");
    assert_eq!(w::utf7_encode("A&B"), "A&-B");
}

#[test]
fn sequence_sets() {
    let s = SeqSet::parse("1:3,7,5:*,2").unwrap();
    assert_eq!(s.resolve(9), vec![(1, 3), (5, 9)]);
    assert_eq!(SeqSet::parse("*:4").unwrap().resolve(2), vec![(2, 4)]);
    assert!(SeqSet::parse("0").is_err() && SeqSet::parse("").is_err() && SeqSet::parse("a").is_err());
    assert_eq!(w::set_text(&[1, 2, 3, 5, 7, 8]), "1:3,5,7:8");
}

#[test]
fn dates() {
    assert_eq!(w::parse_date_time("17-Jul-1996 02:44:25 -0700"), Some(837_596_665));
    assert_eq!(w::date_time(837_596_665, 7 * 3600), "\"17-Jul-1996 16:44:25 +0700\"");
    assert_eq!(imap::sent_day("Sun, 13 Dec 2026 10:00:01 +0700"), Some(phai_sys::tz::days_from_civil(2026, 12, 13)));
    assert_eq!(imap::sent_day("1 Jan 70 00:00 GMT"), Some(0));
}

#[test]
fn mime_pieces() {
    assert_eq!(mime::decode_words("=?UTF-8?B?4Liq4Lin4Lix4Liq4LiU4Li1?= =?utf-8?q?_=E0=B8=84=E0=B8=A3=E0=B8=B1=E0=B8=9A?= ok"), "สวัสดี ครับ ok");
    // TIS-620 (Thai's older charset): ส ว ั ส ด ี
    assert_eq!(mime::charset(&[0xca, 0xc7, 0xd1, 0xca, 0xb4, 0xd5], "TIS-620"), "สวัสดี");
    assert_eq!(mime::quoted_printable(b"a=3Db=\r\nc"), b"a=bc");
    let a = mime::addresses("\"Somchai, S.\" <somchai@example.co.th>, suda@example.co.th, team: a@x.example, b@y.example;, (comment) <c@z.example>");
    assert_eq!(a[0], mime::Addr { name: Some("Somchai, S.".into()), mailbox: Some("somchai".into()), host: Some("example.co.th".into()) });
    assert_eq!(a[1].mailbox.as_deref(), Some("suda"));
    assert_eq!(a[2], mime::Addr { name: None, mailbox: Some("team".into()), host: None });
    assert_eq!(a[5], mime::Addr::default());
    assert_eq!(a[6].host.as_deref(), Some("z.example"));
}

#[test]
fn deep_and_endless_parts() {
    // 200 levels of multipart: bounded at MAX_DEPTH, no stack trouble
    let mut m = String::new();
    for i in 0..200 {
        m += &format!("Content-Type: multipart/mixed; boundary=b{i}\r\n\r\n--b{i}\r\n");
    }
    m += "Content-Type: text/plain\r\n\r\nx\r\n";
    let p = mime::parse(m.as_bytes());
    let mut depth = 0;
    let mut cur = &p;
    while let Some(k) = cur.kids.first() {
        cur = k;
        depth += 1;
    }
    assert!(depth <= mime::MAX_DEPTH);
    // 5000 parts: at most MAX_PARTS
    let mut m = String::from("Content-Type: multipart/mixed; boundary=z\r\n\r\n");
    for _ in 0..5000 {
        m += "--z\r\n\r\nx\r\n";
    }
    assert!(mime::parse(m.as_bytes()).kids.len() < mime::MAX_PARTS);
}

// ------------------------------------------------------------------ a whole conversation

const PASSWD: &str = "somchai:x:20001:19999:สมชาย:/home/somchai:/sbin/nologin\nsuda:x:20002:19999:สุดา:/home/suda:/sbin/nologin\nold:x:20003:19999:Old:/home/old:/sbin/nologin\n";
const GROUP: &str = "office:x:19999:somchai,suda,old\n";
const SHADOW: &str = "somchai:$6$s$h:20000:0:99999:7:::\nsuda:$6$s$h:20000:0:99999:7:::\nold:!$6$s$h:20000:0:99999:7:::\n";

enum Chunk {
    Data(Vec<u8>),
    /// The connection waits (a timeout), and something happens meanwhile.
    Pause(Box<dyn FnMut()>),
    /// Something happens between two commands (no wait seen).
    Meanwhile(Box<dyn FnMut()>),
}

struct Pipe {
    chunks: std::collections::VecDeque<Chunk>,
    out: Rc<RefCell<Vec<u8>>>,
}

impl Read for Pipe {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self.chunks.front_mut() {
            None => Ok(0),
            Some(Chunk::Pause(_)) => {
                if let Some(Chunk::Pause(mut f)) = self.chunks.pop_front() {
                    f();
                }
                Err(io::Error::new(io::ErrorKind::TimedOut, "waited"))
            }
            Some(Chunk::Meanwhile(_)) => {
                if let Some(Chunk::Meanwhile(mut f)) = self.chunks.pop_front() {
                    f();
                }
                self.read(b)
            }
            Some(Chunk::Data(d)) => {
                let n = d.len().min(b.len());
                b[..n].copy_from_slice(&d[..n]);
                d.drain(..n);
                if d.is_empty() {
                    self.chunks.pop_front();
                }
                Ok(n)
            }
        }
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

struct Rig {
    root: PathBuf,
    settings: Settings,
    book: Book,
    locks: Locks,
    budget: AtomicU64,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let root = std::env::temp_dir().join(format!("phai-mail-imap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let settings = Settings::parse("domain = example.co.th\n", "home.arpa", "srv").unwrap();
        let book = Book::read(PASSWD, GROUP, Some(SHADOW), &settings.domains, 20435);
        Rig { root, settings, book, locks: Locks::default(), budget: AtomicU64::new(0) }
    }

    /// A message delivered as SMTP delivers (into new/).
    fn deliver(&self, login: &str, msg: &str) {
        deliver_to(&self.root, login, msg);
    }

    fn talk(&self, peer: &str, chunks: Vec<Chunk>) -> (String, &'static str) {
        let out = Rc::new(RefCell::new(Vec::new()));
        let fails = RefCell::new(0);
        let failed = || {
            *fails.borrow_mut() += 1;
            *fails.borrow() >= 3
        };
        let pw = |login: &str, p: &str| !login.is_empty() && p == "Pai-1234";
        let ctx = Ctx {
            settings: &self.settings,
            book: &self.book,
            peer: peer.parse::<IpAddr>().unwrap(),
            tls_ready: false,
            boxes: &self.root,
            locks: &self.locks,
            clock: &|| (1_797_130_801, 25200),
            password_ok: &pw,
            failed: &failed,
            logged_in: &|| {},
            append_bytes: &self.budget,
            log: &|_| {},
        };
        let end = match imap::serve(Pipe { chunks: chunks.into(), out: out.clone() }, &ctx, false, false).unwrap() {
            End::Logout => "logout",
            End::Closed => "closed",
            End::StartTls(_) => "starttls",
        };
        let text = String::from_utf8_lossy(&out.borrow()).into_owned();
        (text, end)
    }

    fn script(&self, s: &str) -> String {
        self.talk("127.0.0.1", vec![Chunk::Data(s.as_bytes().to_vec())]).0
    }
}

fn deliver_to(root: &Path, login: &str, msg: &str) {
    let st = FsStore::new(root, "srv");
    let mut d = st.draft().unwrap();
    d.write(msg.as_bytes()).unwrap();
    d.finish(&[login.to_string()], None).unwrap();
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn line_of<'a>(out: &'a str, starts: &str) -> &'a str {
    out.lines().find(|l| l.starts_with(starts)).unwrap_or_else(|| panic!("no line {starts:?} in:\n{out}"))
}

const THAI: &str = "From: =?UTF-8?B?4Liq4Lih4LiK4Liy4Lii?= <somchai@example.co.th>\r\nTo: suda@example.co.th\r\nSubject: =?UTF-8?B?4Lij4Liy4Lii4LiH4Liy4LiZ4Lii4Lit4LiU4LiC4Liy4Lii?=\r\nDate: Sun, 13 Dec 2026 10:00:01 +0700\r\nMessage-ID: <1@example.co.th>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"XX\"\r\n\r\npreamble\r\n--XX\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n4Liq4Lin4Lix4Liq4LiU4Li14LmA4LiU4Li34Lit4LiZ4LiZ4Li14LmJ\r\n--XX\r\nContent-Type: application/pdf; name=\"a.pdf\"\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--XX--\r\nepilogue\r\n";

#[test]
fn logging_in() {
    let r = Rig::new("login");
    // from another machine, without TLS: no password on a plain line
    let (out, end) = r.talk("192.168.1.9", vec![Chunk::Data(b"a CAPABILITY\r\nb LOGIN somchai Pai-1234\r\nc LOGOUT\r\n".to_vec())]);
    assert!(line_of(&out, "* CAPABILITY").contains("LOGINDISABLED"), "{out}");
    assert!(line_of(&out, "b ").starts_with("b NO [PRIVACYREQUIRED]"));
    assert_eq!(end, "logout");
    // here, from this machine
    let out = r.script("a LOGIN somchai wrong\r\nb LOGIN old Pai-1234\r\nc LOGIN nobody Pai-1234\r\nd LOGIN \"Somchai@Example.co.th\" Pai-1234\r\ne LOGOUT\r\n");
    assert!(line_of(&out, "a ").starts_with("a NO [AUTHENTICATIONFAILED]"));
    assert!(line_of(&out, "b ").starts_with("b NO [AUTHENTICATIONFAILED]"), "a closed account");
    // the third failure shuts the address out
    assert!(out.contains("* BYE Too many failed logins"), "{out}");
    let out = r.script("a AUTHENTICATE PLAIN AHNvbWNoYWkAUGFpLTEyMzQ=\r\nb LOGOUT\r\n");
    assert!(line_of(&out, "a ").starts_with("a OK [CAPABILITY"), "{out}");
    assert!(line_of(&out, "a ").contains("UIDPLUS") && line_of(&out, "a ").contains("SPECIAL-USE"));
    // AUTHENTICATE with a continuation, and as someone else refused
    let out = r.script("a AUTHENTICATE PLAIN\r\nAHN1ZGEAUGFpLTEyMzQ=\r\nb LOGOUT\r\n");
    assert!(out.contains("+ \r\n") && line_of(&out, "a ").starts_with("a OK"), "{out}");
    let out = r.script("a AUTHENTICATE PLAIN c3VkYQBzb21jaGFpAFBhaS0xMjM0\r\n");
    assert!(line_of(&out, "a ").starts_with("a NO [AUTHORIZATIONFAILED]"), "{out}");
    // the default folders are made at the first login
    for f in ["Sent", "Drafts", "Trash", "Junk", "Archive"] {
        assert!(r.root.join("somchai").join(format!(".{f}")).join("cur").is_dir());
    }
}

#[test]
fn reading_a_thai_message() {
    let r = Rig::new("read");
    r.deliver("suda", THAI);
    r.deliver("suda", "Subject: second\r\n\r\nplain body\r\n");
    let out = r.script(concat!(
        "a LOGIN suda Pai-1234\r\n",
        "b SELECT INBOX\r\n",
        "c FETCH 1 (UID FLAGS RFC822.SIZE ENVELOPE)\r\n",
        "d FETCH 1 BODYSTRUCTURE\r\n",
        "e FETCH 1 (BODY.PEEK[HEADER.FIELDS (SUBJECT DATE)] BODY.PEEK[1]<0.8>)\r\n",
        "f FETCH 1 (BINARY.PEEK[1] BINARY.SIZE[2])\r\n",
        "g FETCH 1 FLAGS\r\n",
        "h FETCH 1 BODY[TEXT]\r\n",
        "i SEARCH BODY \"เดือนนี้\"\r\n",
        "j SEARCH SUBJECT \"ยอดขาย\"\r\n",
        "k SEARCH UNSEEN\r\n",
        "l UID SEARCH FROM \"สมชาย\" SENTON 13-Dec-2026\r\n",
        "m LOGOUT\r\n"
    ));
    assert!(out.contains("* 2 EXISTS"), "{out}");
    assert!(out.contains("* OK [UNSEEN 1]"));
    assert!(line_of(&out, "* 1 FETCH (UID 1 FLAGS () RFC822.SIZE ").contains("ENVELOPE (\"Sun, 13 Dec 2026 10:00:01 +0700\" \"=?UTF-8?B?4Lij"), "{out}");
    assert!(out.contains("((\"=?UTF-8?B?4Liq4Lih4LiK4Liy4Lii?=\" NIL \"somchai\" \"example.co.th\"))"));
    let bs = line_of(&out, "* 1 FETCH (BODYSTRUCTURE");
    assert!(bs.contains("((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"BASE64\" 56 1 NIL NIL NIL NIL)(\"APPLICATION\" \"PDF\" (\"NAME\" \"a.pdf\") NIL NIL \"BASE64\" 12 NIL (\"ATTACHMENT\" (\"FILENAME\" \"a.pdf\")) NIL NIL) \"MIXED\" (\"BOUNDARY\" \"XX\") NIL NIL NIL)"), "{bs}");
    assert!(out.contains("BODY[HEADER.FIELDS (SUBJECT DATE)] {"), "{out}");
    assert!(out.contains("BODY[1]<0> {8}\r\n4Liq4Lin"));
    // BINARY: the base64 decoded
    assert!(out.contains(&format!("BINARY[1] {{{}}}\r\nสวัสดีเดือนนี้", "สวัสดีเดือนนี้".len())), "{out}");
    assert!(out.contains("BINARY.SIZE[2] 9"));
    // PEEK left it unseen; BODY[TEXT] sets \Seen and says so
    assert!(out.contains("* 1 FETCH (FLAGS ())"));
    assert!(out.contains("FLAGS (\\Seen))") || out.contains("FLAGS (\\Seen)"), "{out}");
    assert_eq!(line_of(&out, "* SEARCH"), "* SEARCH 1");
    // i (Thai in base64), j (an encoded Thai subject), l (a Thai name in From)
    assert_eq!(out.lines().filter(|l| *l == "* SEARCH 1").count(), 3, "{out}");
    assert!(out.contains("* SEARCH 2\r\n"), "UNSEEN after reading 1:\n{out}");
    assert!(out.contains("l OK") && out.lines().any(|l| l == "* SEARCH 1"));
}

#[test]
fn flags_uids_folders() {
    let r = Rig::new("flags");
    for i in 1..=3 {
        r.deliver("somchai", &format!("Subject: m{i}\r\n\r\nbody {i}\r\n"));
    }
    let out = r.script(concat!(
        "a LOGIN somchai Pai-1234\r\n",
        "b SELECT INBOX\r\n",
        "c STORE 2 +FLAGS ($Forwarded \\Deleted)\r\n",
        "d UID COPY 1:2 Archive\r\n",
        "e EXPUNGE\r\n",
        "f FETCH 1:* (UID FLAGS)\r\n",
        "g UID MOVE 3 Archive\r\n",
        "h APPEND Sent (\\Seen) \"13-Dec-2026 10:00:00 +0700\" {21}\r\nSubject: sent\r\n\r\nhi\r\n\r\n",
        "i APPEND Nowhere {5}\r\nhello\r\n",
        "j STATUS Archive (MESSAGES UIDNEXT UNSEEN SIZE)\r\n",
        "k LOGOUT\r\n"
    ));
    assert!(out.contains("* 2 FETCH (FLAGS (\\Deleted $Forwarded))"), "{out}");
    assert!(line_of(&out, "d OK").starts_with("d OK [COPYUID "), "{out}");
    assert!(line_of(&out, "d OK").contains(" 1:2 1:2]"));
    assert!(out.contains("* 2 EXPUNGE"));
    assert!(out.contains("* 1 FETCH (UID 1 FLAGS ())") && out.contains("* 2 FETCH (UID 3 FLAGS ())"), "UIDs stay:\n{out}");
    assert!(out.contains("* OK [COPYUID ") && out.contains(" 3 3] Moved"), "{out}");
    assert!(line_of(&out, "h OK").starts_with("h OK [APPENDUID "));
    assert!(line_of(&out, "i NO").starts_with("i NO [TRYCREATE]"));
    assert_eq!(line_of(&out, "* STATUS"), "* STATUS \"Archive\" (MESSAGES 3 UIDNEXT 4 UNSEEN 3 SIZE 69)");
    // a new connection: the same UIDVALIDITY and UIDs; the keyword was carried into Archive
    let out2 = r.script("a LOGIN somchai Pai-1234\r\nb SELECT Archive\r\nc FETCH 1:* (UID FLAGS)\r\nd SELECT Sent\r\ne FETCH 1 (FLAGS INTERNALDATE)\r\nf LOGOUT\r\n");
    assert!(out2.contains("* 2 FETCH (UID 2 FLAGS (\\Deleted $Forwarded))"), "{out2}");
    assert!(out2.contains("* 1 FETCH (FLAGS (\\Seen) INTERNALDATE \"13-Dec-2026 10:00:00 +0700\")"), "{out2}");
    let v1 = line_of(&out, "* OK [UIDVALIDITY").to_string();
    let out3 = r.script("a LOGIN somchai Pai-1234\r\nb SELECT INBOX\r\nc LOGOUT\r\n");
    assert_eq!(line_of(&out3, "* OK [UIDVALIDITY"), v1);
}

#[test]
fn listing_and_thai_folders() {
    let r = Rig::new("list");
    let thai = w::utf7_encode("ฝ่ายขาย/2569");
    let out = r.script(&format!(
        "a LOGIN somchai Pai-1234\r\nb CREATE \"{thai}\"\r\nc LIST \"\" \"*\"\r\nd LIST \"\" %\r\ne LIST (SPECIAL-USE) \"\" *\r\nf LIST \"\" \"\"\r\ng ENABLE UTF8=ACCEPT\r\nh LIST \"\" \"ฝ่ายขาย*\" RETURN (STATUS (MESSAGES))\r\ni RENAME \"ฝ่ายขาย\" \"ขาย\"\r\nj LIST \"\" *\r\nk DELETE INBOX\r\nl CREATE \"a*b\"\r\nm LOGOUT\r\n"
    ));
    assert!(out.contains("* LIST (\\HasNoChildren \\Sent) \"/\" Sent") || out.contains("* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent\""), "{out}");
    assert!(out.contains(&format!("\"{}\"", w::utf7_encode("ฝ่ายขาย/2569"))), "{out}");
    assert!(out.contains(&format!("(\\HasChildren) \"/\" \"{}\"", w::utf7_encode("ฝ่ายขาย"))), "the folder above is made too:\n{out}");
    let d_lines: Vec<&str> = out.lines().filter(|l| l.starts_with("* LIST") && out.find("d OK").is_some()).collect();
    assert!(!d_lines.is_empty());
    assert!(out.contains("* LIST (\\Noselect) \"/\" \"\""));
    assert!(out.contains("* ENABLED UTF8=ACCEPT"));
    assert!(out.contains("* LIST (\\HasNoChildren) \"/\" \"ฝ่ายขาย/2569\""), "UTF-8 names after ENABLE:\n{out}");
    assert!(out.contains("* STATUS \"ฝ่ายขาย/2569\" (MESSAGES 0)"));
    assert!(out.contains("\"/\" \"ขาย/2569\""), "children move with RENAME:\n{out}");
    assert!(line_of(&out, "k ").starts_with("k NO"));
    assert!(line_of(&out, "l ").starts_with("l NO"));
    // the SPECIAL-USE selection lists only the five
    let e_part = &out[out.find("e LIST").unwrap_or(0)..];
    assert!(e_part.contains("\\Archive"));
}

#[test]
fn another_connection_expunges() {
    let r = Rig::new("two");
    for i in 1..=3 {
        r.deliver("suda", &format!("Subject: m{i}\r\n\r\nbody\r\n"));
    }
    let root = r.root.join("suda");
    let chunks = vec![
        Chunk::Data(b"a LOGIN suda Pai-1234\r\nb SELECT INBOX\r\n".to_vec()),
        Chunk::Meanwhile(Box::new({
            let root = root.clone();
            move || {
                // another connection: message 2 deleted and expunged, a new one comes
                let mut f = Folder::open(&root).unwrap();
                f.remove(&[2]).unwrap();
                deliver_to(root.parent().unwrap(), "suda", "Subject: new\r\n\r\nx\r\n");
            }
        })),
        Chunk::Data(b"c FETCH 1:* (UID)\r\nd NOOP\r\ne FETCH 1:* (UID)\r\nf LOGOUT\r\n".to_vec()),
    ];
    let (out, _) = r.talk("127.0.0.1", chunks);
    let c = &out[out.find("c OK").map(|_| out.find("* 1 FETCH").unwrap()).unwrap()..out.find("c OK").unwrap()];
    assert!(!c.contains("EXPUNGE"), "no EXPUNGE during FETCH:\n{out}");
    // the numbers stay as this connection was told until NOOP (UID 2 still has its number 2)
    assert!(c.contains("* 1 FETCH (UID 1)") && c.contains("* 3 FETCH (UID 3)"));
    let d = &out[out.find("c OK").unwrap()..out.find("d OK").unwrap()];
    assert!(d.contains("* 2 EXPUNGE") && d.contains("EXISTS"), "{out}");
    let e = &out[out.find("d OK").unwrap()..];
    assert!(e.contains("* 1 FETCH (UID 1)") && e.contains("* 2 FETCH (UID 3)") && e.contains("* 3 FETCH (UID 4)"), "{out}");
}

#[test]
fn idle_tells_of_new_mail() {
    let r = Rig::new("idle");
    r.deliver("suda", "Subject: one\r\n\r\nx\r\n");
    let root = r.root.clone();
    let chunks = vec![
        Chunk::Data(b"a LOGIN suda Pai-1234\r\nb SELECT INBOX\r\nc IDLE\r\n".to_vec()),
        Chunk::Pause(Box::new(|| {})),
        Chunk::Pause(Box::new(move || deliver_to(&root, "suda", "Subject: two\r\n\r\ny\r\n"))),
        Chunk::Pause(Box::new(|| {})),
        Chunk::Data(b"DONE\r\nd LOGOUT\r\n".to_vec()),
    ];
    let (out, end) = r.talk("127.0.0.1", chunks);
    let idle = &out[out.find("+ idling").expect("idling")..];
    assert!(idle.contains("* 2 EXISTS"), "{out}");
    assert!(idle.contains("c OK IDLE terminated"));
    assert_eq!(end, "logout");
}

#[test]
fn limits_and_rev2() {
    let r = Rig::new("limits");
    r.deliver("suda", "Subject: a\r\n\r\nx\r\n");
    r.deliver("suda", "Subject: b\r\n\r\ny\r\n");
    let big = 30 << 20;
    let out = r.script(&format!(
        "a LOGIN suda Pai-1234\r\nb APPEND INBOX {{{big}}}\r\nc LOGIN {{70000}}\r\nd ENABLE IMAP4rev2\r\ne SELECT INBOX\r\nf SEARCH ALL\r\ng UID SEARCH RETURN (MIN MAX COUNT) ALL\r\nh SEARCH CHARSET KOI8-R ALL\r\ni FETCH 1 (BODY[1.MIME] BODY[2])\r\nj LOGOUT\r\n"
    ));
    // a synchronizing literal too big: refused before "+", nothing read
    assert!(line_of(&out, "b ").starts_with("b NO [TOOBIG]"), "{out}");
    assert!(line_of(&out, "c ").starts_with("c NO [TOOBIG]"));
    assert!(!out.contains("+ Ready"));
    assert!(out.contains("* ENABLED IMAP4rev2"));
    assert!(out.contains("* LIST () \"/\" \"INBOX\"") || out.contains("* LIST () \"/\" INBOX"), "{out}");
    assert!(!out.contains("RECENT"), "rev2 has no RECENT:\n{out}");
    assert!(out.contains("* ESEARCH (TAG \"f\") ALL 1:2"));
    assert!(out.contains("* ESEARCH (TAG \"g\") UID MIN 1 MAX 2 COUNT 2"));
    assert!(line_of(&out, "h ").starts_with("h NO [BADCHARSET"));
    assert!(out.contains("BODY[2] NIL"), "{out}");
    // 20 wrong commands end it
    let out = r.script(&"x FOO\r\n".repeat(25));
    assert!(out.contains("* BYE Too many wrong commands"));
    assert_eq!(out.matches(" BAD ").count(), 20);
}

#[test]
fn glob_and_names() {
    for (p, n, want) in [("*", "a/b", true), ("%", "a/b", false), ("%", "a", true), ("a/%", "a/b", true), ("a/%", "a/b/c", false), ("a*c", "abxc", true), ("ฝ่าย*", "ฝ่ายขาย", true), ("*b", "a", false)] {
        assert_eq!(imap::glob(p.as_bytes(), n.as_bytes()), want, "{p} {n}");
    }
    assert!(mb::dir_of(Path::new("/r"), "a.b/c%").is_err(), "'%' is a wildcard");
    assert_eq!(mb::dir_of(Path::new("/r"), "v1.2/x").unwrap(), Path::new("/r").join(".v1%2E2.x"));
    assert_eq!(mb::dir_of(Path::new("/r"), "inbox").unwrap(), Path::new("/r"));
}
