//! phai-http's certificate, part 1, the asking side a browser uses (`client::Conn`): RFC 9112 and
//! RFC 9110 clause by clause, against answers written out byte by byte. The table: docs/cert/phai-http.md.

use phai_http::client::{ClientLimits, Conn};
use phai_http::Error;
use std::io::{Cursor, Read, Write};

/// A connection whose answers are written in advance; what is sent is kept.
struct Wire {
    from: Cursor<Vec<u8>>,
    to: Vec<u8>,
}

impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.from.read(b)
    }
}

impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.to.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn conn(answers: &[u8]) -> Conn<Wire> {
    Conn::new(Wire { from: Cursor::new(answers.to_vec()), to: Vec::new() })
}

fn sent(c: &Conn<Wire>) -> String {
    String::from_utf8_lossy(&c.get_ref().to).into_owned()
}

#[test]
fn s9_3_one_connection_carries_request_after_request() {
    let mut c = conn(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\ntwo\r\n0\r\n\r\nHTTP/1.1 204 No Content\r\n\r\n");
    assert_eq!(c.exchange("GET", "/a", "example.com", &[], b"").unwrap().response.body, b"ok");
    assert!(c.reusable());
    assert_eq!(c.exchange("GET", "/b?x=1", "example.com", &[("Accept", "*/*")], b"").unwrap().response.body, b"two");
    assert_eq!(c.exchange("GET", "/c", "example.com", &[], b"").unwrap().response.status, 204);
    assert!(c.reusable());
    assert_eq!(sent(&c), "GET /a HTTP/1.1\r\nHost: example.com\r\n\r\nGET /b?x=1 HTTP/1.1\r\nHost: example.com\r\nAccept: */*\r\n\r\nGET /c HTTP/1.1\r\nHost: example.com\r\n\r\n");
}

#[test]
fn s9_6_close_from_either_side_ends_the_connection() {
    let mut c = conn(b"HTTP/1.1 200 OK\r\nConnection: keep-alive, close\r\nContent-Length: 0\r\n\r\n");
    c.exchange("GET", "/", "h", &[], b"").unwrap();
    assert!(!c.reusable());
    assert!(c.send("GET", "/", "h", &[], b"").is_err(), "nothing more on a closed connection");
    let mut c = conn(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    c.exchange("GET", "/", "h", &[("Connection", "close")], b"").unwrap();
    assert!(!c.reusable(), "we said close");
}

#[test]
fn s9_3_http_1_0_persists_only_with_keep_alive() {
    let mut c = conn(b"HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\nx");
    assert_eq!(c.exchange("GET", "/", "h", &[], b"").unwrap().minor, 0);
    assert!(!c.reusable());
    let mut c = conn(b"HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\nContent-Length: 1\r\n\r\nx");
    c.exchange("GET", "/", "h", &[], b"").unwrap();
    assert!(c.reusable());
}

#[test]
fn s6_3_8_a_body_framed_by_the_close_ends_the_connection() {
    let mut c = conn(b"HTTP/1.1 200 OK\r\n\r\nall of it");
    assert_eq!(c.exchange("GET", "/", "h", &[], b"").unwrap().response.body, b"all of it");
    assert!(!c.reusable());
}

#[test]
fn s6_3_1_head_204_304_have_no_body_and_the_connection_goes_on() {
    let mut c = conn(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\nHTTP/1.1 304 Not Modified\r\nContent-Length: 9\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nz");
    assert!(c.exchange("HEAD", "/", "h", &[], b"").unwrap().response.body.is_empty());
    assert!(c.exchange("GET", "/", "h", &[("If-None-Match", "\"a\"")], b"").unwrap().response.body.is_empty());
    assert_eq!(c.exchange("GET", "/", "h", &[], b"").unwrap().response.body, b"z", "the next answer read where it starts");
}

#[test]
fn rfc9110_15_2_interim_answers_are_skipped_up_to_a_limit() {
    let mut c = conn(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </s.css>; rel=preload\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    let a = c.exchange("POST", "/f", "h", &[], b"q=1").unwrap();
    assert_eq!((a.response.status, a.response.body.as_slice()), (200, &b"ok"[..]));
    assert!(sent(&c).contains("Content-Length: 3\r\n\r\nq=1"));
    let many = b"HTTP/1.1 102 Processing\r\n\r\n".repeat(17);
    let mut c = conn(&many);
    assert!(c.exchange("GET", "/", "h", &[], b"").is_err());
    assert!(!c.reusable());
    // 101 is final: the connection belongs to the protocol asked for
    let mut c = conn(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n");
    assert_eq!(c.exchange("GET", "/ws", "h", &[("Upgrade", "websocket"), ("Connection", "Upgrade")], b"").unwrap().response.status, 101);
    assert!(!c.reusable());
}

#[test]
fn s6_3_11_2_framing_read_two_ways_is_refused_and_the_connection_dropped() {
    for bad in [
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n3\r\nabc\r\n0\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3 3\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
        b"HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        b"HTTP/1.1 200 OK\r\n Folded: no\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nBad Name: x\r\n\r\n",
    ] {
        let mut c = conn(bad);
        assert!(c.exchange("GET", "/", "h", &[], b"").is_err(), "{}", String::from_utf8_lossy(bad));
        assert!(!c.reusable(), "{}", String::from_utf8_lossy(bad));
    }
}

#[test]
fn s4_the_status_line() {
    for bad in [&b"HTTP/2 200 OK\r\n\r\n"[..], b"HTTP/1.1 20 OK\r\n\r\n", b"HTTP/1.1 2000 OK\r\n\r\n", b"HTTP/1.1 099 x\r\n\r\n", b"http/1.1 200 OK\r\n\r\n", b"HTTP/1.1 200 O\x01K\r\n\r\n", b"ICY 200 OK\r\n\r\n"] {
        assert!(conn(bad).exchange("GET", "/", "h", &[], b"").is_err(), "{}", String::from_utf8_lossy(bad));
    }
    assert!(matches!(conn(b"HTTP/2.0 200 OK\r\n\r\n").exchange("GET", "/", "h", &[], b""), Err(Error::Version)));
    // an empty reason phrase is allowed (4)
    assert_eq!(conn(b"HTTP/1.1 404 \r\nContent-Length: 0\r\n\r\n").exchange("GET", "/", "h", &[], b"").unwrap().response.status, 404);
}

#[test]
fn s3_a_request_that_would_say_something_else_is_never_written() {
    let mut c = conn(b"");
    for (m, t, h, hs) in [
        ("GET", "/a b", "h", vec![]),
        ("GET", "/a\r\nX: y", "h", vec![]),
        ("GET", "/#frag", "h", vec![]),
        ("GE T", "/", "h", vec![]),
        ("GET", "/", "h\r\nX: y", vec![]),
        ("GET", "/", "evil.example/x", vec![]),
        ("GET", "/", "user@h", vec![]),
        ("GET", "/", "", vec![]),
        ("GET", "/", "h", vec![("X", "a\r\nInjected: 1")]),
        ("GET", "/", "h", vec![("Bad Name", "1")]),
        ("GET", "/", "h", vec![("Host", "other")]),
        ("GET", "/", "h", vec![("Content-Length", "0")]),
        ("GET", "/", "h", vec![("Transfer-Encoding", "chunked")]),
    ] {
        assert!(c.send(m, t, h, &hs, b"").is_err(), "{m} {t} {h} {hs:?}");
    }
    assert_eq!(sent(&c), "", "nothing was written");
    assert!(c.reusable(), "a refused request does not spoil the connection");
}

#[test]
fn limits_hold_for_heads_and_bodies() {
    let small = ClientLimits { body: 4, head_bytes: 64, headers: 3, ..ClientLimits::default() };
    let mut c = Conn::with_limits(Wire { from: Cursor::new(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabcde".to_vec()), to: vec![] }, small);
    assert!(matches!(c.exchange("GET", "/", "h", &[], b""), Err(Error::BodyTooLarge)));
    let mut c = Conn::with_limits(Wire { from: Cursor::new(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n".to_vec()), to: vec![] }, small);
    assert!(matches!(c.exchange("GET", "/", "h", &[], b""), Err(Error::BodyTooLarge)));
    let mut c = Conn::with_limits(Wire { from: Cursor::new(b"HTTP/1.1 200 OK\r\nA: 1\r\nB: 2\r\nC: 3\r\nD: 4\r\n\r\n".to_vec()), to: vec![] }, small);
    assert!(matches!(c.exchange("GET", "/", "h", &[], b""), Err(Error::HeadersTooLarge)));
    let long = format!("HTTP/1.1 200 OK\r\nA: {}\r\n\r\n", "x".repeat(200));
    let mut c = Conn::with_limits(Wire { from: Cursor::new(long.into_bytes()), to: vec![] }, small);
    assert!(c.exchange("GET", "/", "h", &[], b"").is_err());
    // a length of a petabyte is refused before anything is held
    let mut c = conn(b"HTTP/1.1 200 OK\r\nContent-Length: 999999999999999\r\n\r\n");
    assert!(matches!(c.exchange("GET", "/", "h", &[], b""), Err(Error::BodyTooLarge)));
    // a server that ends the connection inside the head or body
    for cut in [&b"HTTP/1.1 200 OK\r\nContent-"[..], b"HTTP/1.1 200", b""] {
        assert!(conn(cut).exchange("GET", "/", "h", &[], b"").is_err());
    }
}

#[test]
fn rfc9110_8_4_content_codings_undone_last_first_within_a_limit() {
    use phai_http::client::decode;
    let text = b"<html>".repeat(1000);
    let res = |enc: &str, body: Vec<u8>| phai_http::Response { status: 200, headers: vec![("Content-Encoding".into(), enc.into())], body };
    assert_eq!(decode(&res("gzip", phai_gzip::gzip(&text)), 1 << 20).unwrap(), text);
    assert_eq!(decode(&res("X-GZIP", phai_gzip::gzip(&text)), 1 << 20).unwrap(), text);
    assert_eq!(decode(&res("deflate", phai_gzip::zlib(&text)), 1 << 20).unwrap(), text);
    // applied gzip then deflate: undone deflate first
    assert_eq!(decode(&res("gzip, deflate", phai_gzip::zlib(&phai_gzip::gzip(&text))), 1 << 20).unwrap(), text);
    assert_eq!(decode(&res("identity", text.clone()), 1 << 20).unwrap(), text);
    let plain = phai_http::Response { status: 200, headers: vec![], body: text.clone() };
    assert_eq!(decode(&plain, 1 << 20).unwrap(), text);
    // a bomb: 6 MB of zeros from a few kilobytes, limit 1 MB
    let bomb = phai_gzip::gzip(&vec![0u8; 6 << 20]);
    assert!(bomb.len() < 64 * 1024);
    assert!(matches!(decode(&res("gzip", bomb), 1 << 20), Err(Error::BodyTooLarge)));
    // not known, too many, broken
    assert!(decode(&res("compress", text.clone()), 1 << 20).is_err());
    assert!(decode(&res("gzip, gzip, gzip", text.clone()), 1 << 20).is_err());
    assert!(decode(&res("gzip", text.clone()), 1 << 20).is_err());
    let mut cut = phai_gzip::gzip(&text);
    cut.truncate(cut.len() - 4);
    assert!(decode(&res("gzip", cut), 1 << 20).is_err(), "a gzip without its end is not a whole body");
}
