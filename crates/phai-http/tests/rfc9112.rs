//! phai-http's certificate, part 1: RFC 9112 (HTTP/1.1 message syntax), clause by clause, on the
//! server side. Each test names the clause and the RFC's own keyword (MUST, SHOULD, MAY); the
//! table that maps every clause to its test is docs/cert/phai-http.md. A failing test here means
//! phai-http does not keep the standard.

use phai_http::{read_request, request_framing, Framing, Limits, Request};

/// The request read from `raw`, or the status the server must answer (None: the connection ends).
fn read(raw: &[u8]) -> Result<Request, Option<u16>> {
    let mut r: &[u8] = raw;
    match read_request(&mut r, &Limits::default()) {
        Ok(Some(req)) => Ok(req),
        Ok(None) => Err(None),
        Err(e) => Err(e.status()),
    }
}

fn status(raw: &[u8]) -> Option<u16> {
    match read(raw) {
        Ok(_) => Some(200),
        Err(s) => s,
    }
}

// ---- 2.2 Message parsing ----

#[test]
fn s2_2_bare_cr_must_be_rejected() {
    // MUST consider the element invalid or replace each bare CR with SP: phai-http rejects.
    assert_eq!(status(b"GET /a\rb HTTP/1.1\r\nHost: x\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: x\r\nA: b\rc\r\n\r\n"), Some(400));
}

#[test]
fn s2_2_lone_lf_may_be_taken_as_line_end() {
    assert_eq!(status(b"GET / HTTP/1.1\nHost: x\n\n"), Some(200));
}

#[test]
fn s2_2_empty_lines_before_the_request_line_should_be_ignored() {
    assert_eq!(status(b"\r\n\r\nGET / HTTP/1.1\r\nHost: x\r\n\r\n"), Some(200));
}

#[test]
fn s2_3_major_version_other_than_1_gets_505() {
    assert_eq!(status(b"GET / HTTP/2.0\r\nHost: x\r\n\r\n"), Some(505));
}

#[test]
fn s2_3_version_grammar_is_one_digit_each() {
    assert_eq!(status(b"GET / HTTP/1.10\r\nHost: x\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / http/1.1\r\nHost: x\r\n\r\n"), Some(400));
}

// ---- 3 Request line ----

#[test]
fn s3_request_line_is_single_spaced_three_parts() {
    assert_eq!(status(b"GET  / HTTP/1.1\r\nHost: x\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / HTTP/1.1 extra\r\nHost: x\r\n\r\n"), Some(400));
    assert_eq!(status(b"G(T / HTTP/1.1\r\nHost: x\r\n\r\n"), Some(400));
}

#[test]
fn s3_a_request_line_of_8000_octets_should_be_taken_and_longer_gets_414() {
    let ok = format!("GET /{} HTTP/1.1\r\nHost: x\r\n\r\n", "a".repeat(8000 - 15));
    assert_eq!(status(ok.as_bytes()), Some(200));
    let long = format!("GET /{} HTTP/1.1\r\nHost: x\r\n\r\n", "a".repeat(9000));
    assert_eq!(status(long.as_bytes()), Some(414));
}

#[test]
fn s3_2_host_must_be_there_once_in_http_1_1() {
    // MUST respond with 400 to a 1.1 request without Host, and to more than one Host.
    assert_eq!(status(b"GET / HTTP/1.1\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / HTTP/1.0\r\n\r\n"), Some(200));
}

#[test]
fn s3_2_target_forms() {
    let r = read(b"GET http://x/a/b?c=1 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    assert_eq!((r.path.as_str(), r.query.as_str()), ("/a/b", "c=1"));
    assert_eq!(read(b"OPTIONS * HTTP/1.1\r\nHost: x\r\n\r\n").unwrap().path, "*");
    assert_eq!(status(b"GET a/b HTTP/1.1\r\nHost: x\r\n\r\n"), Some(400));
}

// ---- 5 Field syntax ----

#[test]
fn s5_1_whitespace_before_the_colon_must_get_400() {
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost : x\r\n\r\n"), Some(400));
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding : chunked\r\n\r\n0\r\n\r\n"), Some(400));
}

#[test]
fn s5_1_ows_around_the_value_is_removed() {
    let r = read(b"GET / HTTP/1.1\r\nHost:   x \t\r\n\r\n").unwrap();
    assert_eq!(r.header("host"), Some("x"));
}

#[test]
fn s5_2_obs_fold_is_rejected_with_400() {
    // A server MUST either reject with 400 or replace the fold with SP: phai-http rejects.
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: x\r\nA: b\r\n c\r\n\r\n"), Some(400));
}

#[test]
fn s5_nul_in_a_value_is_rejected() {
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: x\r\nA: b\0c\r\n\r\n"), Some(400));
}

#[test]
fn limits_too_many_or_too_large_fields_get_431() {
    let mut many = String::from("GET / HTTP/1.1\r\nHost: x\r\n");
    for i in 0..100 {
        many.push_str(&format!("X-{i}: y\r\n"));
    }
    many.push_str("\r\n");
    assert_eq!(status(many.as_bytes()), Some(431));
    let big = format!("GET / HTTP/1.1\r\nHost: x\r\nA: {}\r\n\r\n", "y".repeat(20_000));
    assert_eq!(status(big.as_bytes()), Some(431));
}

// ---- 6 Message body ----

#[test]
fn s6_1_a_transfer_coding_other_than_chunked_gets_501() {
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n"), Some(501));
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n"), Some(501));
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: xchunked\r\n\r\n"), Some(501));
}

#[test]
fn s6_1_transfer_encoding_in_http_1_0_must_be_treated_as_faulty_framing() {
    assert_eq!(status(b"POST / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), Some(400));
}

#[test]
fn s6_3_both_transfer_encoding_and_content_length_are_refused() {
    // MAY reject; MUST close the connection after if it doesn't. phai-http rejects (no smuggling).
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), Some(400));
}

#[test]
fn s6_3_an_invalid_content_length_must_get_400() {
    for cl in ["abc", "-1", "+5", "0x10", "1 2", "", "99999999999999999999"] {
        let raw = format!("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: {cl}\r\n\r\n");
        assert_eq!(status(raw.as_bytes()), Some(400), "Content-Length: {cl:?}");
    }
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab"), Some(400));
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 2, 3\r\n\r\nab"), Some(400));
}

#[test]
fn s6_3_equal_content_lengths_count_as_one() {
    let r = read(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 2, 2\r\n\r\nab").unwrap();
    assert_eq!(r.body, b"ab");
}

#[test]
fn s6_3_a_request_with_neither_field_has_no_body() {
    let mut raw: &[u8] = b"POST / HTTP/1.1\r\nHost: x\r\n\r\nGET /next HTTP/1.1\r\nHost: x\r\n\r\n";
    let first = read_request(&mut raw, &Limits::default()).unwrap().unwrap();
    assert!(first.body.is_empty());
    assert_eq!(request_framing(&first).unwrap(), Framing::None);
    // What follows is the next request, never this one's body.
    let next = read_request(&mut raw, &Limits::default()).unwrap().unwrap();
    assert_eq!(next.path, "/next");
}

#[test]
fn s6_3_a_body_shorter_than_its_content_length_is_incomplete() {
    // MUST consider the message incomplete and close the connection: no status, an error.
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nabc"), None);
}

#[test]
fn limits_a_body_over_the_limit_gets_413_before_it_is_read() {
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 999999999999\r\n\r\n"), Some(413));
}

// ---- 7.1 Chunked ----

#[test]
fn s7_1_chunks_extensions_and_trailers() {
    let r = read(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3;ext=1\r\nabc\r\n2\r\nde\r\n0\r\nX-Trailer: t\r\n\r\n").unwrap();
    assert_eq!(r.body, b"abcde");
}

#[test]
fn s7_1_a_chunk_size_that_is_not_hex_or_overflows_is_refused() {
    for size in ["g", "-1", "", "FFFFFFFFFFFFFFFFFFFF", "0x3"] {
        let raw = format!("POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\nabc\r\n0\r\n\r\n");
        assert_eq!(status(raw.as_bytes()), Some(400), "size {size:?}");
    }
}

#[test]
fn s7_1_chunk_data_longer_than_its_size_is_refused() {
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n0\r\n\r\n"), Some(400));
}

#[test]
fn s7_1_a_chunked_body_that_ends_early_is_incomplete() {
    assert_eq!(status(b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"), None);
}

#[test]
fn limits_a_chunked_body_over_the_limit_gets_413() {
    let raw = format!("POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n", (1 << 20) + 1);
    assert_eq!(status(raw.as_bytes()), Some(413));
}
