//! The print server (พม1): the spool through power cuts and limits, the config, the IPP head read
//! piece by piece, and the whole way from a computer through the server to a pretend printer.

use crate::ipp::{self, status, Attr, HeadLimits, Message};
use crate::server::{Config, Queue, Server};
use crate::spool::{Job, Limits, Refuse, Spool, State};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("phai-print-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn take(s: &mut Spool, queue: &str, doc: &[u8]) -> u32 {
    let id = s.reserve(doc.len() as u64).unwrap();
    let n = Spool::receive(s.dir(), id, &mut &doc[..], s.limits.job_bytes).unwrap();
    s.commit(Job::new(id, queue, "somchai", "ใบเสนอราคา", "image/pwg-raster", n, 1000), b"attrs").unwrap();
    id
}

#[test]
fn a_power_cut_loses_no_job_that_was_accepted() {
    let d = dir("power");
    let mut s = Spool::open(&d, Limits::default()).unwrap();
    let a = take(&mut s, "office", b"first document");
    let b = take(&mut s, "office", b"second");
    s.set(a, |j| j.state = State::Processing).unwrap();
    // what a power cut leaves: a half-written document, a document never recorded, a half-written record
    std::fs::write(d.join("9.doc.part"), b"half").unwrap();
    std::fs::write(d.join("8.doc"), b"no record").unwrap();
    std::fs::write(d.join("3.job.tmp"), b"queue = off").unwrap();
    drop(s);
    let s = Spool::open(&d, Limits::default()).unwrap();
    // the job being sent is sent again; the waiting one still waits; the leftovers are gone
    assert_eq!(s.get(a).map(|j| (j.state, j.reason.as_str())), Some((State::Pending, "restarted")));
    assert_eq!(s.get(b).map(|j| j.state), Some(State::Pending));
    assert_eq!(std::fs::read(s.doc_path(a)).unwrap(), b"first document");
    assert_eq!(s.get(a).unwrap().name, "ใบเสนอราคา");
    for gone in ["9.doc.part", "8.doc", "3.job.tmp"] {
        assert!(!d.join(gone).exists(), "{gone}");
    }
    assert_eq!(s.next_pending("office").map(|j| j.id), Some(a));
}

#[test]
fn numbers_never_come_back_and_finished_jobs_are_cleared() {
    let d = dir("numbers");
    let limits = Limits { keep_finished: 2, ..Limits::default() };
    let mut s = Spool::open(&d, limits).unwrap();
    s.clock = || 1000;
    let ids: Vec<u32> = (0..5).map(|_| take(&mut s, "office", b"x")).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    for id in &ids {
        s.set(*id, |j| j.state = State::Completed).unwrap();
        // a finished job keeps its record, not its document
        assert!(!s.doc_path(*id).exists());
    }
    // only the 2 newest records stay, on disk too
    assert_eq!(s.jobs().iter().map(|j| j.id).collect::<Vec<_>>(), [4, 5]);
    assert!(!d.join("1.job").exists() && d.join("5.job").exists());
    for id in [4, 5] {
        s.set(id, |j| j.state = State::Completed).unwrap();
    }
    drop(s);
    let mut s = Spool::open(&d, limits).unwrap();
    s.clock = || 1000;
    assert_eq!(take(&mut s, "office", b"y"), 6);
    // a record older than keep_secs goes when the next job finishes
    s.clock = || 1000 + 91 * 86400;
    s.set(6, |j| j.state = State::Canceled).unwrap();
    assert_eq!(s.jobs().iter().map(|j| j.id).collect::<Vec<_>>(), [6]);
}

#[test]
fn a_full_queue_and_a_document_too_large_are_refused() {
    let d = dir("limits");
    let mut s = Spool::open(&d, Limits { job_bytes: 10, spool_bytes: 25, pending: 3, ..Limits::default() }).unwrap();
    // over the job's size: nothing stays on the disk
    let id = s.reserve(0).unwrap();
    assert!(matches!(Spool::receive(&d, id, &mut &[0u8; 11][..], 10), Err(Refuse::TooLarge)));
    s.abandon(id);
    assert_eq!(std::fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name() != "last-id").count(), 0);
    assert!(matches!(s.reserve(11), Err(Refuse::TooLarge)));
    take(&mut s, "office", b"0123456789");
    take(&mut s, "office", b"0123456789");
    // 20 of 25 bytes are waiting: one of 10 more would pass the spool's size
    assert!(matches!(s.reserve(10), Err(Refuse::Full)));
    take(&mut s, "office", b"1234");
    assert!(!s.accepting());
    assert!(matches!(s.reserve(0), Err(Refuse::Full)));
}

#[test]
fn the_config() {
    let c = Config::parse("listen = 127.0.0.1:8631\nspool = /tmp/sp\nmax_job_mb = 50\n[queue]\nname = office\ntitle = เครื่องพิมพ์ชั้น 2 # the second floor\nuri = ipp://192.168.1.40/ipp/print\n[queue]\nname = color\nuri = ipp://192.168.1.41:8631/ipp/print\n").unwrap();
    assert_eq!(c.listen, "127.0.0.1:8631");
    assert_eq!(c.limits.job_bytes, 50 << 20);
    assert_eq!(c.queues[0], Queue { name: "office".into(), title: "เครื่องพิมพ์ชั้น 2".into(), uri: "ipp://192.168.1.40/ipp/print".into() });
    assert_eq!(c.queues[1].name, "color");
    for (bad, why) in [
        ("listn = 1", "\"listn\" is not known"),
        ("[queue]\nname = Office\nuri = ipp://a/ipp/print", "a name is 1-32"),
        ("[queue]\nname = a\nuri = lpd://a", "is not ipp://"),
        ("[queue]\nname = a\nuri = ipp://a\n[queue]\nname = a\nuri = ipp://b", "named twice"),
        ("max_job_mb = many", "not a number"),
    ] {
        let e = Config::parse(bad).unwrap_err();
        assert!(e.contains(why), "{bad:?}: {e}");
    }
}

fn print_request(uri: &str, doc: &[u8]) -> Message {
    let mut m = Message::request(ipp::PRINT_JOB, 5, uri);
    m.op(Attr::new(ipp::NAME, "requesting-user-name", b"somchai")).op(Attr::new(ipp::NAME, "job-name", "ใบเสนอราคา".as_bytes())).op(Attr::new(ipp::MIME, "document-format", b"image/pwg-raster"));
    m.groups.push((ipp::JOB, vec![Attr::int_value(ipp::INTEGER, "copies", 2), Attr::new(ipp::KEYWORD, "sides", b"two-sided-long-edge")]));
    m.data = doc.to_vec();
    m
}

#[test]
fn the_head_is_read_and_the_document_left() {
    let m = print_request("ipp://s/printers/office", b"RaS2 the document");
    let b = m.to_bytes();
    let mut r = &b[..];
    let head = Message::read_head(&mut r, HeadLimits::default()).unwrap();
    assert_eq!(r, b"RaS2 the document");
    let mut whole = head.clone();
    whole.data = r.to_vec();
    assert_eq!(whole, Message::parse(&b).unwrap());
    // past its limits, or cut short, it is refused
    assert!(Message::read_head(&mut &b[..], HeadLimits { bytes: 40, values: 100 }).is_err());
    assert!(Message::read_head(&mut &b[..], HeadLimits { bytes: 1 << 20, values: 3 }).is_err());
    assert!(Message::read_head(&mut &b[..20], HeadLimits::default()).is_err());
}

/// What the pretend printer received.
#[derive(Default)]
struct Got {
    jobs: Vec<(Message, usize, u32)>,
}

/// A pretend IPP Everywhere printer on 127.0.0.1: answers Get-Printer-Attributes, takes Print-Job
/// (keeping its attributes, the document's length and CRC), says every job is completed.
fn pretend_printer() -> (String, Arc<Mutex<Got>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("ipp://{}/ipp/print", l.local_addr().unwrap());
    let got = Arc::new(Mutex::new(Got::default()));
    let g = Arc::clone(&got);
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let Ok(Some(req)) = phai_http::read_request(&mut r, &phai_http::Limits { body: 64 << 20, ..Default::default() }) else { continue };
            let Ok(m) = Message::parse(&req.body) else { continue };
            let mut a = Message::response(&m, status::OK, "");
            match m.code {
                ipp::GET_PRINTER_ATTRIBUTES => a.groups.push((
                    ipp::PRINTER,
                    vec![
                        Attr::new(ipp::TEXT, "printer-make-and-model", b"Pretend Laser 1000"),
                        Attr::int_value(ipp::ENUM, "printer-state", 3),
                        Attr::set(ipp::KEYWORD, "printer-state-reasons", &["none"]),
                        Attr::set(ipp::MIME, "document-format-supported", &["image/pwg-raster", "application/pdf"]),
                        Attr::new(ipp::URI, "printer-uri-supported", b"ipp://pretend/ipp/print"),
                    ],
                )),
                ipp::PRINT_JOB => {
                    let crc = phai_gzip::crc32(&m.data);
                    let n = m.data.len();
                    g.lock().unwrap().jobs.push((Message { data: Vec::new(), ..m.clone() }, n, crc));
                    a.groups.push((ipp::JOB, vec![Attr::int_value(ipp::INTEGER, "job-id", 77), Attr::int_value(ipp::ENUM, "job-state", 5)]));
                }
                ipp::GET_JOB_ATTRIBUTES => a.groups.push((ipp::JOB, vec![Attr::int_value(ipp::ENUM, "job-state", 9), Attr::int_value(ipp::INTEGER, "job-impressions-completed", 3)])),
                _ => a.code = status::OPERATION_NOT_SUPPORTED,
            }
            let mut w = c;
            let _ = phai_http::Response::new(200).with("Content-Type", "application/ipp").body(a.to_bytes()).write_to(&mut w, 0, false);
        }
    });
    (uri, got)
}

/// A print server on 127.0.0.1 in front of `printer`, with its sender running.
fn server(name: &str, printer: &str) -> (Arc<Server>, String) {
    let conf = Config { listen: "127.0.0.1:0".into(), spool: dir(name), queues: vec![Queue { name: "office".into(), title: "เครื่องพิมพ์ชั้น 2".into(), uri: printer.into() }], ..Config::default() };
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("ipp://{}/printers/office", l.local_addr().unwrap());
    let s = Server::new(conf).unwrap();
    let s2 = Arc::clone(&s);
    std::thread::spawn(move || s2.serve(l));
    let s3 = Arc::clone(&s);
    std::thread::spawn(move || s3.sender(0));
    (s, at)
}

fn job_state(at: &str, id: i32) -> (i32, String) {
    let mut m = Message::request(ipp::GET_JOB_ATTRIBUTES, 9, at);
    m.op(Attr::int_value(ipp::INTEGER, "job-id", id)).op(Attr::set(ipp::KEYWORD, "requested-attributes", &["job-state", "job-state-reasons"]));
    let r = crate::send(at, &m).unwrap();
    (r.attr("job-state").and_then(|a| a.int()).unwrap_or(0), r.attr("job-state-reasons").map(|a| a.text().join(",")).unwrap_or_default())
}

fn wait_for(at: &str, id: i32, state: i32) -> String {
    let t = Instant::now();
    loop {
        let (s, why) = job_state(at, id);
        if s == state {
            return why;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "job {id} is still {s} ({why})");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_job_goes_through_the_server_to_the_printer() {
    let (printer, got) = pretend_printer();
    let (s, at) = server("through", &printer);
    assert!(s.refresh(&s.conf.queues[0]));
    // what phaid announces: the queue, its title, the printer's formats
    let announce = std::fs::read_to_string(s.conf.spool.join("announce")).unwrap();
    assert_eq!(announce, "office\tเครื่องพิมพ์ชั้น 2\timage/pwg-raster,application/pdf\tF\tF\tF\n");
    // the server speaks for the printer: its formats and model, the server's own address
    let mut m = Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, &at);
    m.op(Attr::set(ipp::KEYWORD, "requested-attributes", &["all"]));
    let r = crate::send(&at, &m).unwrap();
    assert!(r.ok());
    let text = |n: &str| r.attr(n).map(|a| a.text()).unwrap_or_default();
    assert_eq!(text("printer-make-and-model"), ["Pretend Laser 1000"]);
    assert_eq!(text("printer-info"), ["เครื่องพิมพ์ชั้น 2"]);
    assert_eq!(text("printer-uri-supported"), [at.as_str()]);
    assert!(text("document-format-supported").contains(&"image/pwg-raster".to_string()));
    assert_eq!(r.attr("printer-state").and_then(|a| a.int()), Some(3));

    // 8 MB of document: on the printer byte for byte, with the person's choices and Thai name
    let doc: Vec<u8> = (0..8 << 20).map(|i: u32| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let r = crate::send(&at, &print_request(&at, &doc)).unwrap();
    assert!(r.ok(), "0x{:04x}", r.code);
    let id = r.attr("job-id").and_then(|a| a.int()).unwrap();
    assert_eq!(r.attr("job-uri").map(|a| a.text()), Some(vec![format!("{}/jobs/{id}", at.trim_end_matches("/printers/office"))]));
    wait_for(&at, id, 9);
    let got = got.lock().unwrap();
    let (m, n, crc) = &got.jobs[0];
    assert_eq!((*n, *crc), (doc.len(), phai_gzip::crc32(&doc)));
    assert_eq!(m.attr("job-name").unwrap().text(), ["ใบเสนอราคา"]);
    assert_eq!(m.attr("requesting-user-name").unwrap().text(), ["somchai"]);
    assert_eq!(m.attr("copies").and_then(|a| a.int()), Some(2));
    assert_eq!(m.attr("sides").unwrap().text(), ["two-sided-long-edge"]);
    assert_eq!(m.attr("printer-uri").unwrap().text(), [printer.as_str()]);
    drop(got);
    // its document is gone from the server; its record is listed among the completed
    assert!(!s.spool.lock().unwrap().doc_path(id as u32).exists());
    let mut m = Message::request(ipp::GET_JOBS, 2, &at);
    m.op(Attr::new(ipp::KEYWORD, "which-jobs", b"completed")).op(Attr::set(ipp::KEYWORD, "requested-attributes", &["job-id", "job-name", "job-originating-user-name"]));
    let r = crate::send(&at, &m).unwrap();
    assert_eq!(r.attr("job-id").and_then(|a| a.int()), Some(id));
    assert_eq!(r.attr("job-name").unwrap().text(), ["ใบเสนอราคา"]);
    // a finished job cannot be canceled; a format the printer does not take is refused before it comes
    let mut m = Message::request(ipp::CANCEL_JOB, 3, &at);
    m.op(Attr::int_value(ipp::INTEGER, "job-id", id)).op(Attr::new(ipp::NAME, "requesting-user-name", b"somchai"));
    assert_eq!(crate::send(&at, &m).unwrap().code, status::NOT_POSSIBLE);
    let mut m = print_request(&at, b"%!PS");
    m.groups[0].1[5] = Attr::new(ipp::MIME, "document-format", b"application/postscript");
    let r = crate::send(&at, &m).unwrap();
    assert_eq!(r.code, status::FORMAT_NOT_SUPPORTED);
    assert!(r.attr("status-message").unwrap().text()[0].contains("image/pwg-raster"));
    // a printer name the server does not have
    let other = at.replace("/printers/office", "/printers/none");
    assert_eq!(crate::send(&other, &Message::request(ipp::GET_PRINTER_ATTRIBUTES, 4, &other)).unwrap().code, status::NOT_FOUND);
}

#[test]
fn a_job_waits_while_the_printer_is_off_and_can_be_canceled() {
    // a port nothing listens on: the printer is off
    let off = TcpListener::bind("127.0.0.1:0").unwrap();
    let printer = format!("ipp://{}/ipp/print", off.local_addr().unwrap());
    drop(off);
    let (s, at) = server("off", &printer);
    let r = crate::send(&at, &print_request(&at, b"RaS2 page")).unwrap();
    assert!(r.ok(), "0x{:04x}", r.code);
    let id = r.attr("job-id").and_then(|a| a.int()).unwrap();
    // tried, and back in the queue waiting for the printer
    let why = wait_for(&at, id, 3);
    let t = Instant::now();
    while s.spool.lock().unwrap().get(id as u32).unwrap().tries == 0 {
        assert!(t.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    let why2 = wait_for(&at, id, 3);
    assert!(why == "job-queued" || why2 == "printer-stopped", "{why} {why2}");
    // the printer is off, so it shows stopped, offline
    let r = crate::send(&at, &Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, &at)).unwrap();
    assert_eq!(r.attr("printer-state").and_then(|a| a.int()), Some(5));
    // someone else may not cancel it; its sender may
    let mut m = Message::request(ipp::CANCEL_JOB, 3, &at);
    m.op(Attr::int_value(ipp::INTEGER, "job-id", id)).op(Attr::new(ipp::NAME, "requesting-user-name", b"somsri"));
    assert_eq!(crate::send(&at, &m).unwrap().code, status::FORBIDDEN);
    m.groups[0].1[4] = Attr::new(ipp::NAME, "requesting-user-name", b"somchai");
    assert!(crate::send(&at, &m).unwrap().ok());
    assert_eq!(job_state(&at, id).0, 7);
    assert!(!s.spool.lock().unwrap().doc_path(id as u32).exists());
}

#[test]
fn a_chunked_job_after_100_continue() {
    // as Windows and CUPS send: Expect: 100-continue, then the body in chunks
    let (printer, got) = pretend_printer();
    let (_s, at) = server("chunked", &printer);
    let addr = at.strip_prefix("ipp://").unwrap().split('/').next().unwrap().to_string();
    let body = print_request(&at, &vec![7u8; 300_000]).to_bytes();
    let mut c = TcpStream::connect(&addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(c, "POST /printers/office HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/ipp\r\nExpect: 100-continue\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert_eq!(line, "HTTP/1.1 100 Continue\r\n");
    r.read_line(&mut line).unwrap();
    for part in body.chunks(65_000) {
        write!(c, "{:x}\r\n", part.len()).unwrap();
        c.write_all(part).unwrap();
        c.write_all(b"\r\n").unwrap();
    }
    c.write_all(b"0\r\n\r\n").unwrap();
    let res = phai_http::read_response(&mut r, false).unwrap();
    let m = Message::parse(&res.body).unwrap();
    assert!(m.ok(), "0x{:04x}", m.code);
    let id = m.attr("job-id").and_then(|a| a.int()).unwrap();
    wait_for(&at, id, 9);
    assert_eq!(got.lock().unwrap().jobs[0].1, 300_000);
    let mut rest = Vec::new();
    let _ = r.read_to_end(&mut rest);
}

#[test]
fn a_found_printer_s_queue_name() {
    use crate::server::queue_name_for;
    let taken = vec!["brother-hl-l2350dw".to_string()];
    assert_eq!(queue_name_for("Brother HL-L2350DW", &[]), "brother-hl-l2350dw");
    assert_eq!(queue_name_for("Brother HL-L2350DW", &taken), "brother-hl-l2350dw-2");
    assert_eq!(queue_name_for("เครื่องพิมพ์ชั้น 2", &[]), "2");
    assert_eq!(queue_name_for("เครื่องพิมพ์", &[]), "printer");
    assert!(queue_name_for("  --HP LaserJet Pro M404dn (ห้องบัญชี) with a very long name--  ", &[]).len() <= 32);
    assert!(Config::parse("find = no\n").map(|c| !c.find).unwrap());
    assert!(Config::parse("find = maybe\n").is_err());
}

/// One request by ipps (TLS from the first byte, RFC 7472), not checking the test's certificate.
fn ipps(addr: &str, path: &str, auth: Option<(&str, &str)>, m: &Message) -> (u16, Vec<(String, String)>, Option<Message>) {
    let c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut t = phai_tls::Tls::connect(c, "localhost", phai_tls::Verify::None).unwrap();
    let body = m.to_bytes();
    let mut head = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    if let Some((u, p)) = auth {
        head += &format!("Authorization: Basic {}\r\n", crate::access::tests::encode(format!("{u}:{p}").as_bytes()));
    }
    head += "\r\n";
    t.write_all(head.as_bytes()).unwrap();
    t.write_all(&body).unwrap();
    t.flush().unwrap();
    let mut r = BufReader::new(t);
    let res = phai_http::read_response(&mut r, false).unwrap();
    let ipp = Message::parse(&res.body).ok();
    (res.status, res.headers, ipp)
}

#[test]
fn ipps_and_who_may_print() {
    // the people: somchai in the group office, nid not, kob closed
    let d = dir("people");
    let hash = phai_crypto::shacrypt::sha512_crypt("รหัสลับ".as_bytes(), b"saltsalt", None);
    std::fs::write(d.join("passwd"), "somchai:x:1000:1000::/home/somchai:/bin/sh\nnid:x:1001:1001::/home/nid:/bin/sh\nkob:x:1002:1002::/home/kob:/bin/sh\n").unwrap();
    std::fs::write(d.join("group"), "office:x:2001:somchai,kob\n").unwrap();
    std::fs::write(d.join("shadow"), format!("somchai:{hash}:20000:0:99999:7:::\nnid:{hash}:20000:0:99999:7:::\nkob:!{hash}:20000:0:99999:7:::\n")).unwrap();
    // the role's certificate, as phaid makes it: signed by the office's authority
    let ca_key = phai_tls::x509::key_from([7; 32]);
    let ca = phai_tls::x509::make_ca("Phai Server CA test", ca_key, [1; 16], 1_800_000_000).unwrap();
    let made = phai_tls::x509::make_server("Phai Server CA test", &ca_key, phai_tls::x509::key_from([9; 32]), &["localhost".into()], &["127.0.0.1".parse().unwrap()], [2; 16], 1_800_000_000).unwrap();
    std::fs::write(d.join("print.der"), &made.der).unwrap();
    std::fs::write(d.join("print.key"), made.key).unwrap();
    std::fs::write(d.join("ca.der"), &ca.der).unwrap();

    let (printer, got) = pretend_printer();
    let conf = Config {
        listen: "127.0.0.1:0".into(),
        spool: dir("ipps"),
        queues: vec![Queue { name: "office".into(), title: "เครื่องพิมพ์ชั้น 2".into(), uri: printer }],
        allow: vec!["office".into()],
        people: crate::access::Files { passwd: d.join("passwd"), group: d.join("group"), shadow: d.join("shadow") },
        cert: d.join("print.der"),
        key: d.join("print.key"),
        ca: d.join("ca.der"),
        admin_token: Some("token-of-the-test".into()),
        ..Config::default()
    };
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let s = Server::new(conf).unwrap();
    let s2 = Arc::clone(&s);
    std::thread::spawn(move || s2.serve(l));
    let s3 = Arc::clone(&s);
    std::thread::spawn(move || s3.sender(0));
    assert!(s.refresh(&s.conf.queues[0]));
    s.announce();
    assert!(std::fs::read_to_string(s.conf.spool.join("announce")).unwrap().ends_with("\tT\n"), "announced as ipps with a sign-in");
    let plain = format!("ipp://{addr}/printers/office");
    let secure = format!("ipps://{addr}/printers/office");

    // the printer's description is anyone's, and says it is reached by ipps with a sign-in
    let r = crate::send(&plain, &Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, &plain)).unwrap();
    assert!(r.ok());
    assert_eq!(r.attr("printer-uri-supported").unwrap().text(), [secure.as_str()]);
    assert_eq!(r.attr("uri-security-supported").unwrap().text(), ["tls"]);
    assert_eq!(r.attr("uri-authentication-supported").unwrap().text(), ["basic"]);
    let (code, _, r) = ipps(&addr, "/printers/office", None, &Message::request(ipp::GET_PRINTER_ATTRIBUTES, 1, &secure));
    assert_eq!(code, 200);
    assert_eq!(r.unwrap().attr("printer-make-and-model").unwrap().text(), ["Pretend Laser 1000"]);

    // printing on plain ipp: told to come by TLS, before any password is sent
    let doc = vec![0x5a; 300_000];
    let e = crate::send(&plain, &print_request(&plain, &doc)).unwrap_err();
    assert!(e.contains("426"), "{e}");
    // by ipps: no sign-in, a wrong password, a closed account, a person outside the group
    let (code, h, _) = ipps(&addr, "/printers/office", None, &print_request(&secure, &doc));
    assert_eq!(code, 401);
    assert!(h.iter().any(|(k, v)| k.eq_ignore_ascii_case("www-authenticate") && v.starts_with("Basic realm=")));
    assert_eq!(ipps(&addr, "/printers/office", Some(("somchai", "ผิด")), &print_request(&secure, &doc)).0, 401);
    assert_eq!(ipps(&addr, "/printers/office", Some(("kob", "รหัสลับ")), &print_request(&secure, &doc)).0, 401, "a closed account");
    assert_eq!(ipps(&addr, "/printers/office", Some(("nid", "รหัสลับ")), &print_request(&secure, &doc)).0, 403);
    assert!(got.lock().unwrap().jobs.is_empty(), "nothing went to the printer");

    // the right person: the job is theirs (not the name the request gives), with the pages printed
    let mut m = print_request(&secure, &doc);
    m.groups[0].1[2] = Attr::new(ipp::NAME, "requesting-user-name", b"someone-else");
    let (code, _, r) = ipps(&addr, "/printers/office", Some(("somchai", "รหัสลับ")), &m);
    assert_eq!(code, 200);
    let r = r.unwrap();
    assert!(r.ok(), "0x{:04x}", r.code);
    let id = r.attr("job-id").and_then(|a| a.int()).unwrap();
    assert!(r.attr("job-uri").unwrap().text()[0].starts_with("ipps://"));
    let t = Instant::now();
    loop {
        let j = s.spool.lock().unwrap().get(id as u32).cloned().unwrap();
        if j.state == State::Completed && j.pages == 3 {
            assert_eq!((j.user.as_str(), j.signed), ("somchai", true));
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "{j:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(got.lock().unwrap().jobs[0].1, doc.len());
    // the client's own way (phai-print --user): ipps checked against a root, the password by TLS only
    let mut m = Message::request(ipp::GET_JOBS, 8, &secure);
    m.op(Attr::new(ipp::KEYWORD, "which-jobs", b"completed"));
    assert!(crate::send_as(&plain, &m, Some(("somchai", "รหัสลับ"))).unwrap_err().contains("ipps"), "no password on plain ipp");
    let e = crate::send_as(&secure, &m, Some(("somchai", "รหัสลับ"))).unwrap_err();
    assert!(e.starts_with("ipps:"), "the test's authority is not trusted here: {e}");
    // Get-Job-Attributes needs the sign-in too, and says the pages
    let mut q = Message::request(ipp::GET_JOB_ATTRIBUTES, 7, &secure);
    q.op(Attr::int_value(ipp::INTEGER, "job-id", id)).op(Attr::set(ipp::KEYWORD, "requested-attributes", &["job-originating-user-name", "job-impressions-completed"]));
    assert_eq!(ipps(&addr, "/printers/office", None, &q).0, 401);
    let r = ipps(&addr, "/printers/office", Some(("somchai", "รหัสลับ")), &q).2.unwrap();
    assert_eq!(r.attr("job-originating-user-name").unwrap().text(), ["somchai"]);
    assert_eq!(r.attr("job-impressions-completed").and_then(|a| a.int()), Some(3));
}

/// A request on plain ipp from this machine with the administrator's token, as the window sends it.
fn as_admin(uri: &str, m: &Message, token: &str) -> Message {
    let (host, path) = crate::split_uri(uri).unwrap();
    let r = phai_http::send(&host, "POST", &path, &[("Content-Type", "application/ipp"), ("Authorization", &format!("Bearer {token}"))], &m.to_bytes()).unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    Message::parse(&r.body).unwrap()
}

#[test]
fn the_administrator_from_this_machine() {
    let (printer, _) = pretend_printer();
    let conf = Config {
        listen: "127.0.0.1:0".into(),
        spool: dir("admin"),
        queues: vec![Queue { name: "office".into(), title: "ชั้น 2".into(), uri: printer }],
        allow: vec!["office".into()],
        admin_token: Some("0123456789abcdef".into()),
        ..Config::default()
    };
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("ipp://{}/printers/office", l.local_addr().unwrap());
    let s = Server::new(conf).unwrap();
    let s2 = Arc::clone(&s);
    std::thread::spawn(move || s2.serve(l));
    // a job of somchai's waiting (no sender runs here)
    take(&mut s.spool.lock().unwrap(), "office", b"page");
    // a wrong token is no one: told to come by ipps
    let mut cancel = Message::request(ipp::CANCEL_JOB, 1, &at);
    cancel.op(Attr::int_value(ipp::INTEGER, "job-id", 1)).op(Attr::new(ipp::NAME, "requesting-user-name", b"root"));
    let (host, path) = crate::split_uri(&at).unwrap();
    let r = phai_http::send(&host, "POST", &path, &[("Content-Type", "application/ipp"), ("Authorization", "Bearer 0123456789abcdeX")], &cancel.to_bytes()).unwrap();
    assert_eq!(r.status, 426);
    // the token: anyone's job is canceled, and a job is taken with no sign-in
    assert_eq!(as_admin(&at, &cancel, "0123456789abcdef").code, status::OK);
    assert_eq!(s.spool.lock().unwrap().get(1).unwrap().state, State::Canceled);
    let r = as_admin(&at, &print_request(&at, b"test"), "0123456789abcdef");
    assert!(r.ok(), "0x{:04x}", r.code);
}

#[test]
fn the_config_written_again_reads_the_same() {
    let text = "listen = 0.0.0.0:631\nfind = no\nallow = office, print-ok\nmax_job_mb = 50\nkeep_days = 30\n[queue]\nname = office\ntitle = เครื่องพิมพ์ชั้น 2 # ห้องบัญชี\nuri = ipp://192.168.1.40/ipp/print\n[queue]\nname = color\ntitle = สี\nuri = http://10.0.0.9:631/ipp/print\n";
    let c = Config::parse(text).unwrap();
    let again = Config::parse(&c.to_text()).unwrap();
    assert_eq!(again.to_text(), c.to_text());
    assert_eq!((again.find, again.allow.clone(), again.limits.job_bytes, again.limits.keep_secs), (false, vec!["office".to_string(), "print-ok".into()], 50 << 20, 30 * 86400));
    assert_eq!(again.queues, c.queues);
    assert_eq!(again.queues[0].title, "เครื่องพิมพ์ชั้น 2");
    // a title with a # typed in the window is kept whole but for the mark
    let mut c = c;
    c.queues[1].title = "สี #2\nบรรทัดใหม่".into();
    assert_eq!(Config::parse(&c.to_text()).unwrap().queues[1].title, "สี  2 บรรทัดใหม่");
}

/// บร5ข: while the office moves to a new authority, a machine's certificate from the old one (ca-old.der
/// beside ca.der) is still taken, judged by the old one's own list; retired, it is refused as unknown.
#[test]
fn a_machine_from_the_old_authority_while_the_office_moves() {
    use phai_tls::x509;
    let d = dir("ca-move");
    // machine_ok judges by the real clock
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let old = x509::make_ca_limited("Phai Server CA srv", x509::key_from([1; 32]), [1; 16], now, None).unwrap();
    let new = x509::make_ca_limited("Phai Server CA srv 2", x509::key_from([2; 32]), [2; 16], now, None).unwrap();
    let pk = phai_crypto::p256::public_key(&x509::key_from([3; 32])).unwrap();
    let by_old = x509::make_client("Phai Server CA srv", &old.key, &pk, "desk-01.local", [9; 16], now, 90).unwrap();
    let by_new = x509::make_client("Phai Server CA srv 2", &new.key, &pk, "desk-01.local", [8; 16], now, 90).unwrap();
    std::fs::write(d.join("ca.der"), &new.der).unwrap();
    let conf = Config { ca: d.join("ca.der"), ..Config::default() };
    assert!(crate::server::machine_ok(&conf, &[by_new.clone()]).is_ok());
    assert_eq!(crate::server::machine_ok(&conf, &[by_old.clone()]).err().map(|e| e.0), Some(48), "the old one not kept: unknown");
    std::fs::write(d.join("ca-old.der"), &old.der).unwrap();
    assert_eq!(crate::server::machine_ok(&conf, &[by_old.clone()]).ok().as_deref(), Some("desk-01.local"));
    // revoked on the old one's list
    let list = x509::make_crl("Phai Server CA srv", &old.key, &[(vec![9; 16], now)], 1, now, now + 7 * 86400).unwrap();
    std::fs::write(d.join("ca-old.crl"), &list).unwrap();
    assert_eq!(crate::server::machine_ok(&conf, &[by_old.clone()]).err().map(|e| e.0), Some(44));
    // a list signed by the new one never judges the old one's machines as good
    std::fs::write(d.join("ca-old.crl"), x509::make_crl("Phai Server CA srv 2", &new.key, &[], 1, now, now + 86400).unwrap()).unwrap();
    assert!(crate::server::machine_ok(&conf, &[by_old.clone()]).is_err());
    std::fs::remove_file(d.join("ca-old.crl")).unwrap();
    std::fs::remove_file(d.join("ca-old.der")).unwrap();
    assert_eq!(crate::server::machine_ok(&conf, &[by_old]).err().map(|e| e.0), Some(48), "retired");
    let _ = std::fs::remove_dir_all(&d);
}
