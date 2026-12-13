//! The message that tells a sender their mail could not be delivered, or is late (RFC 3464
//! delivery status notifications, in RFC 6522's multipart/report): a part people read (Thai,
//! then English), the machine-readable status of each recipient, and the original's header
//! (never its body: what was sent stays with the sender who has it). Sent from the null path
//! `<>`, so it is never answered by another notification (RFC 5321 6.1).

use crate::smtp::date;

pub struct Failed<'a> {
    pub addr: &'a str,
    /// What the other side said, or why it could not be reached.
    pub said: &'a str,
    /// The other side's reply code, when it answered (550); else 0.
    pub code: u16,
}

pub struct Report<'a> {
    pub host: &'a str,
    pub sender: &'a str,
    /// Only late (still being tried), not failed.
    pub delayed: bool,
    pub failed: &'a [Failed<'a>],
    /// The original message's header, up to and without its empty line.
    pub header: &'a [u8],
    /// When the original arrived (seconds since 1970).
    pub arrived: i64,
    pub now: i64,
    pub offset: i32,
    /// A unique token for the Message-ID and the boundary.
    pub token: &'a str,
}

/// An RFC 3463 status code from a reply (its enhanced code when it gave one, else from the
/// basic code), and the Action of RFC 3464 2.3.3.
fn status(f: &Failed, delayed: bool) -> String {
    // "550 5.1.1 ..." from a server, or "5.6.7 ..." of this server's own
    let enhanced = f.said.split_whitespace().take(2).find(|w| {
        let p: Vec<&str> = w.split('.').collect();
        p.len() == 3 && matches!(p[0], "4" | "5") && p.iter().all(|x| !x.is_empty() && x.len() <= 3 && x.bytes().all(|b| b.is_ascii_digit()))
    });
    match (enhanced, delayed) {
        (Some(e), false) => {
            match e.strip_prefix('4') {
                // given up after only temporary answers: permanent now, the same detail
                Some(rest) => format!("5{rest}"),
                None => e.to_string(),
            }
        }
        (Some(e), true) => format!("4{}", &e[1..]),
        (None, true) => "4.4.7".into(),
        (None, false) if f.code == 0 => "5.4.7".into(),
        (None, false) => "5.0.0".into(),
    }
}

fn subject(delayed: bool) -> String {
    let thai = if delayed { "เมลของคุณยังส่งไม่ถึง กำลังลองอยู่" } else { "เมลของคุณส่งไม่ถึง" };
    let english = if delayed { "Delayed Mail (still being retried)" } else { "Undelivered Mail Returned to Sender" };
    // RFC 2047: the Thai words as UTF-8 in base64
    format!("=?UTF-8?B?{}?= / {english}", b64(thai.as_bytes()))
}

/// Base64 (RFC 4648), one line.
pub fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(900).collect()
}

/// The whole message, CRLF line ends, ready for a box.
pub fn build(r: &Report) -> Vec<u8> {
    let boundary = format!("phai-dsn-{}", r.token);
    let mut people = String::new();
    if r.delayed {
        people += "เมลที่คุณส่งยังไปไม่ถึงผู้รับต่อไปนี้ เซิร์ฟเวอร์เมลของออฟฟิศจะลองส่งต่อไปเองจนครบ 5 วัน คุณไม่ต้องส่งซ้ำ\r\n";
        people += "หากส่งไม่ได้จริงจะมีเมลแจ้งอีกครั้ง\r\n\r\n";
    } else {
        people += "เมลที่คุณส่งไปไม่ถึงผู้รับต่อไปนี้ และจะไม่ลองส่งอีก\r\n";
        people += "ตรวจที่อยู่ผู้รับแล้วส่งใหม่ หรือแจ้งผู้ดูแลออฟฟิศถ้าเกิดซ้ำ\r\n\r\n";
    }
    for f in r.failed {
        people += &format!("  <{}>\r\n    {}\r\n", clean(f.addr), clean(f.said));
    }
    people += "\r\n";
    people += if r.delayed {
        "Your message has not yet reached the recipients above. The office's mail server keeps trying for up to 5 days; there is no need to send it again.\r\n"
    } else {
        "Your message could not be delivered to the recipients above and will not be tried again.\r\n"
    };
    let mut status_part = format!("Reporting-MTA: dns; {}\r\nArrival-Date: {}\r\n", r.host, date(r.arrived, r.offset));
    for f in r.failed {
        status_part += &format!("\r\nFinal-Recipient: rfc822; {}\r\nAction: {}\r\nStatus: {}\r\n", clean(f.addr), if r.delayed { "delayed" } else { "failed" }, status(f, r.delayed));
        if f.code != 0 {
            status_part += &format!("Diagnostic-Code: smtp; {}\r\n", clean(f.said));
        }
        status_part += &format!("Last-Attempt-Date: {}\r\n", date(r.now, r.offset));
        if r.delayed {
            status_part += &format!("Will-Retry-Until: {}\r\n", date(r.arrived + crate::queue::GIVE_UP as i64, r.offset));
        }
    }
    let mut m = String::new();
    m += &format!("From: =?UTF-8?B?{}?= <MAILER-DAEMON@{}>\r\n", b64("ระบบเมลของออฟฟิศ".as_bytes()), r.host);
    m += &format!("To: <{}>\r\n", clean(r.sender));
    m += &format!("Subject: {}\r\n", subject(r.delayed));
    m += &format!("Date: {}\r\n", date(r.now, r.offset));
    m += &format!("Message-ID: <dsn.{}@{}>\r\n", r.token, r.host);
    m += "Auto-Submitted: auto-replied\r\nMIME-Version: 1.0\r\n";
    m += &format!("Content-Type: multipart/report; report-type=delivery-status;\r\n\tboundary=\"{boundary}\"\r\n\r\n");
    m += "This is a delivery status notification (RFC 3464).\r\n\r\n";
    // 8bit: readable as it is in the box (a notification never leaves the office)
    m += &format!("--{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n");
    m += &people;
    m += &format!("\r\n--{boundary}\r\nContent-Type: message/delivery-status\r\n\r\n");
    m += &status_part;
    m += &format!("\r\n--{boundary}\r\nContent-Type: text/rfc822-headers\r\n\r\n");
    let mut out = m.into_bytes();
    // the original's header as it was, each line ending CRLF, at most 64 KiB
    let head = &r.header[..r.header.len().min(64 << 10)];
    for line in head.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// The header of a message (up to its first empty line).
pub fn header_of(m: &[u8]) -> &[u8] {
    let mut at = 0;
    for line in m.split_inclusive(|&b| b == b'\n') {
        if line == b"\r\n" || line == b"\n" {
            return &m[..at];
        }
        at += line.len();
    }
    m
}
