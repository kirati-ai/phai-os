//! phai-http's certificate, part 1: RFC 9110 (HTTP semantics), the clauses a message reader and
//! writer carries. Named by clause; the rest of 9110 is each server's own (methods, caching...).

use phai_http::{read_request, read_response, Limits, Response};

fn req(raw: &[u8]) -> phai_http::Request {
    let mut r: &[u8] = raw;
    read_request(&mut r, &Limits::default()).unwrap().unwrap()
}

fn written(res: &Response, head: bool) -> String {
    String::from_utf8_lossy(&res.to_bytes(1_780_000_000, head)).into_owned()
}

#[test]
fn s5_1_field_names_are_case_insensitive() {
    let r = req(b"GET / HTTP/1.1\r\nHOST: x\r\nX-Thing: 1\r\n\r\n");
    assert_eq!(r.header("host"), Some("x"));
    assert_eq!(r.header("x-thing"), Some("1"));
    assert_eq!(Response::new(200).with("X-A", "1").header("x-a"), Some("1"));
}

#[test]
fn s5_5_leading_and_trailing_whitespace_is_not_part_of_the_value() {
    assert_eq!(req(b"GET / HTTP/1.1\r\nHost: x\r\nA: \t v w \t\r\n\r\n").header("a"), Some("v w"));
}

#[test]
fn s5_5_a_value_with_cr_lf_or_nul_is_refused() {
    let mut r: &[u8] = b"GET / HTTP/1.1\r\nHost: x\r\nA: a\0b\r\n\r\n";
    assert_eq!(read_request(&mut r, &Limits::default()).err().and_then(|e| e.status()), Some(400));
}

#[test]
fn s6_6_1_an_origin_server_with_a_clock_sends_date() {
    let w = written(&Response::text(200, "hi"), false);
    assert!(w.lines().any(|l| l.starts_with("Date: ") && l.ends_with(" GMT")), "{w}");
}

#[test]
fn s8_6_content_length_matches_the_body_sent() {
    let w = written(&Response::text(200, "hello"), false);
    assert!(w.contains("Content-Length: 5\r\n") && w.ends_with("\r\n\r\nhello"), "{w}");
}

#[test]
fn s8_6_no_content_length_in_204_or_1xx() {
    for s in [204, 101] {
        let w = written(&Response::new(s), false);
        assert!(!w.to_ascii_lowercase().contains("content-length"), "{s}: {w}");
    }
}

#[test]
fn s9_3_2_head_gets_the_fields_of_get_and_no_body() {
    let res = Response::text(200, "hello");
    let w = written(&res, true);
    assert!(w.contains("Content-Length: 5\r\n") && w.ends_with("\r\n\r\n"), "{w}");
}

#[test]
fn s15_4_304_has_no_body() {
    let w = written(&Response::new(304).body(b"x".to_vec()), false);
    assert!(w.ends_with("\r\n\r\n"), "{w}");
}

#[test]
fn s15_the_status_line_written_reads_back() {
    for s in [200u16, 301, 404, 500] {
        let bytes = Response::text(s, "b").to_bytes(1_780_000_000, false);
        let mut r: &[u8] = &bytes;
        let back = read_response(&mut r, false).unwrap();
        assert_eq!((back.status, back.body.as_slice()), (s, &b"b"[..]));
    }
}

#[test]
fn s5_6_2_a_field_name_must_be_a_token() {
    for bad in [&b"GET / HTTP/1.1\r\nHost: x\r\nA(b): 1\r\n\r\n"[..], b"GET / HTTP/1.1\r\nHost: x\r\n: 1\r\n\r\n", b"GET / HTTP/1.1\r\nHost: x\r\nA\x01: 1\r\n\r\n"] {
        let mut r: &[u8] = bad;
        assert_eq!(read_request(&mut r, &Limits::default()).err().and_then(|e| e.status()), Some(400), "{:?}", String::from_utf8_lossy(bad));
    }
}

#[test]
fn s7_2_host_with_a_port_is_kept_whole() {
    assert_eq!(req(b"GET / HTTP/1.1\r\nHost: example.com:8080\r\n\r\n").header("host"), Some("example.com:8080"));
}
