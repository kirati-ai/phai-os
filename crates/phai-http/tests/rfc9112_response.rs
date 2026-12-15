//! phai-http's certificate, part 1 continued: RFC 9112 on the asking side (reading a response).

use phai_http::read_response;

fn res(raw: &[u8], head: bool) -> Result<phai_http::Response, Option<u16>> {
    let mut r: &[u8] = raw;
    read_response(&mut r, head).map_err(|e| e.status())
}

#[test]
fn s4_status_line_and_reason() {
    let r = res(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok", false).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    // the reason phrase may be empty (4: reason-phrase is optional)
    assert_eq!(res(b"HTTP/1.1 204 \r\n\r\n", false).unwrap().status, 204);
}

#[test]
fn s4_status_code_is_three_digits() {
    assert!(res(b"HTTP/1.1 20 OK\r\n\r\n", false).is_err());
    assert!(res(b"HTTP/1.1 2000 OK\r\n\r\n", false).is_err());
    assert!(res(b"HTTP/1.1 abc OK\r\n\r\n", false).is_err());
}

#[test]
fn s2_3_a_major_version_other_than_1_is_refused() {
    assert_eq!(res(b"HTTP/2.0 200 OK\r\n\r\n", false).err(), Some(Some(505)));
}

#[test]
fn s6_3_1_head_1xx_204_304_have_no_body_whatever_their_fields_say() {
    for (raw, head) in [
        (&b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n"[..], true),
        (&b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n"[..], false),
        (&b"HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n"[..], false),
        (&b"HTTP/1.1 100 Continue\r\n\r\n"[..], false),
    ] {
        assert!(res(raw, head).unwrap().body.is_empty(), "{:?}", String::from_utf8_lossy(raw));
    }
}

#[test]
fn s6_3_7_a_response_with_neither_field_runs_to_the_close() {
    let r = res(b"HTTP/1.1 200 OK\r\n\r\nall of it", false).unwrap();
    assert_eq!(r.body, b"all of it");
}

#[test]
fn s6_3_chunked_and_length_framed_responses() {
    assert_eq!(res(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\n\r\n", false).unwrap().body, b"ab");
    assert!(res(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\nab", false).is_err());
    assert!(res(b"HTTP/1.1 200 OK\r\nContent-Length: 1, 2\r\n\r\nab", false).is_err());
    // shorter than Content-Length: incomplete (MUST NOT be taken as whole)
    assert!(res(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nab", false).is_err());
}

#[test]
fn s5_field_rules_hold_for_responses_too() {
    assert!(res(b"HTTP/1.1 200 OK\r\nA : b\r\n\r\n", false).is_err());
    assert!(res(b"HTTP/1.1 200 OK\r\nA: b\r\n c\r\n\r\n", false).is_err());
    assert!(res(b"HTTP/1.1 200 O\rK\r\n\r\n", false).is_err());
}
