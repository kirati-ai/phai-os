use super::*;
use ipp::{Attr, Message};

#[test]
fn rfc_8010_a1_print_job_request() {
    // RFC 8010 A.1, "Print-Job Request": the octets of its table, laid out by hand.
    let mut want: Vec<u8> = vec![0x01, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x01];
    let mut attr = |tag: u8, name: &str, value: &[u8]| {
        want.push(tag);
        want.extend_from_slice(&(name.len() as u16).to_be_bytes());
        want.extend_from_slice(name.as_bytes());
        want.extend_from_slice(&(value.len() as u16).to_be_bytes());
        want.extend_from_slice(value);
    };
    attr(0x47, "attributes-charset", b"utf-8");
    attr(0x48, "attributes-natural-language", b"en-us");
    attr(0x45, "printer-uri", b"ipp://printer.example.com/ipp/print/pinetree");
    attr(0x42, "job-name", b"foobar");
    attr(0x22, "ipp-attribute-fidelity", &[1]);
    want.push(0x02);
    let mut attr = |tag: u8, name: &str, value: &[u8]| {
        want.push(tag);
        want.extend_from_slice(&(name.len() as u16).to_be_bytes());
        want.extend_from_slice(name.as_bytes());
        want.extend_from_slice(&(value.len() as u16).to_be_bytes());
        want.extend_from_slice(value);
    };
    attr(0x21, "copies", &20u32.to_be_bytes());
    attr(0x44, "sides", b"two-sided-long-edge");
    want.push(0x03);
    want.extend_from_slice(b"%!PDF...");

    let m = Message {
        version: (1, 1),
        code: ipp::PRINT_JOB,
        request_id: 1,
        groups: vec![
            (
                ipp::OPERATION,
                vec![
                    Attr::new(ipp::CHARSET, "attributes-charset", b"utf-8"),
                    Attr::new(ipp::LANGUAGE, "attributes-natural-language", b"en-us"),
                    Attr::new(ipp::URI, "printer-uri", b"ipp://printer.example.com/ipp/print/pinetree"),
                    Attr::new(ipp::NAME, "job-name", b"foobar"),
                    Attr::new(ipp::BOOLEAN, "ipp-attribute-fidelity", &[1]),
                ],
            ),
            (ipp::JOB, vec![Attr::new(ipp::INTEGER, "copies", &20u32.to_be_bytes()), Attr::new(ipp::KEYWORD, "sides", b"two-sided-long-edge")]),
        ],
        data: b"%!PDF...".to_vec(),
    };
    assert_eq!(m.to_bytes(), want);
    assert_eq!(Message::parse(&want).unwrap(), m);
}

#[test]
fn a_1setof_value_has_no_name_after_the_first() {
    let mut m = Message::request(ipp::GET_PRINTER_ATTRIBUTES, 7, "ipp://p/ipp/print");
    m.op(Attr { name: "requested-attributes".into(), values: vec![(ipp::KEYWORD, b"printer-state".to_vec()), (ipp::KEYWORD, b"document-format-supported".to_vec())] });
    let b = m.to_bytes();
    let back = Message::parse(&b).unwrap();
    assert_eq!(back.attr("requested-attributes").unwrap().text(), vec!["printer-state", "document-format-supported"]);
    assert_eq!(back, m);
    assert!(Message::parse(&b[..b.len() - 3]).is_err());
}

#[test]
fn pwg_5102_4_sample_gray_bitmap() {
    // PWG 5102.4 4.4.1: the 23x8 1-bit image, three octets a line, encoded as 21 octets.
    let rows: [[u8; 3]; 8] = [
        [0x8F, 0x78, 0xF7],
        [0x76, 0x77, 0x67],
        [0x77, 0x77, 0x77],
        [0x77, 0x77, 0x77],
        [0x77, 0x77, 0x77],
        [0x77, 0x77, 0x77],
        [0x8E, 0x38, 0xE3],
        [0xFF, 0xFF, 0xFF],
    ];
    let page = raster::Page { width: 3, height: 8, dpi: 72, gray: rows.concat() };
    let want = [0x00, 0xFE, 0x8F, 0x78, 0xF7, 0x00, 0xFE, 0x76, 0x77, 0x67, 0x03, 0x02, 0x77, 0x00, 0xFE, 0x8E, 0x38, 0xE3, 0x00, 0x02, 0xFF];
    assert_eq!(raster::bitmap(&page), want);
    assert_eq!(raster::unpack(&want, 3, 8, 1).unwrap(), rows.concat());
}

#[test]
fn long_runs_and_literals_round_trip() {
    let mut row = vec![255u8; 1000];
    for (i, v) in row.iter_mut().enumerate().take(400).skip(300) {
        *v = (i * 7) as u8;
    }
    let mut page = raster::Page::white(1000, 5, 300);
    page.gray[2000..3000].copy_from_slice(&row);
    let b = raster::bitmap(&page);
    assert_eq!(raster::unpack(&b, 1000, 5, 1).unwrap(), page.gray);
}

#[test]
fn the_header_is_table_1() {
    let p = raster::Page::white(2480, 3508, 300);
    let h = raster::header(&p, 1, "iso_a4_210x297mm");
    assert_eq!(h.len(), 1796);
    assert_eq!(&h[..10], b"PwgRaster\0");
    let at = |o: usize| u32::from_be_bytes(h[o..o + 4].try_into().unwrap());
    assert_eq!((at(276), at(280)), (300, 300));
    assert_eq!((at(352), at(356)), (595, 841)); // A4 in points
    assert_eq!((at(372), at(376), at(392)), (2480, 3508, 2480));
    assert_eq!(at(400), 18); // sGray
    assert_eq!(&h[1732..1748], b"iso_a4_210x297mm");
    let doc = raster::document(&[p], "iso_a4_210x297mm");
    assert_eq!(&doc[..4], b"RaS2");
}

#[test]
fn printer_addresses() {
    assert_eq!(split_uri("ipp://192.168.1.20/ipp/print"), Some(("192.168.1.20:631".into(), "/ipp/print".into())));
    assert_eq!(split_uri("ipp://printer.local:8631/ipp/print"), Some(("printer.local:8631".into(), "/ipp/print".into())));
    assert_eq!(split_uri("ipp://p"), Some(("p:631".into(), "/ipp/print".into())));
    assert_eq!(split_uri("lpd://x"), None);
    // IPv6 (RFC 6874): brackets, the zone written %25
    assert_eq!(split_uri("ipp://[fd00:9::1]/ipp/print"), Some(("[fd00:9::1]:631".into(), "/ipp/print".into())));
    assert_eq!(split_uri("ipp://[fd00:9::1]:8631/x"), Some(("[fd00:9::1]:8631".into(), "/x".into())));
    assert_eq!(split_uri("ipp://[fe80::1%25eth1]/ipp/print"), Some(("[fe80::1%eth1]:631".into(), "/ipp/print".into())));
    assert_eq!(split_uri("ipp://[fe80::1%eth1]:631/ipp/print"), Some(("[fe80::1%eth1]:631".into(), "/ipp/print".into())), "a bare % taken too");
}

#[test]
fn a_found_printer_s_address() {
    let none: Vec<String> = Vec::new();
    assert_eq!(uri_for("10.9.0.7", 631, &none), "ipp://10.9.0.7/ipp/print");
    assert_eq!(uri_for("fd00:9::7", 631, &none), "ipp://[fd00:9::7]/ipp/print");
    assert_eq!(uri_for("fe80::7%eth1", 631, &none), "ipp://[fe80::7%25eth1]/ipp/print");
    assert_eq!(uri_for("printer.local", 8631, &["rp=ipp/print/color".into()]), "ipp://printer.local:8631/ipp/print/color");
    assert_eq!(uri_for("p", 631, &["rp=".into()]), "ipp://p/ipp/print", "an empty rp: the usual path");
    assert_eq!(uri_for("p", 631, &["rp=a b?c".into()]), "ipp://p/ipp/print", "an rp no URI can hold: the usual path");
    // what it gives is read back to the same place
    let u = uri_for("fe80::7%eth1", 631, &["rp=ipp/print".into()]);
    assert_eq!(split_uri(&u), Some(("[fe80::7%eth1]:631".into(), "/ipp/print".into())));
}
