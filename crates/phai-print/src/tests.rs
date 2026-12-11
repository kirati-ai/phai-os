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

/// The printer list: written and read back the same; a spoiled or doubled entry, a default no
/// printer has, an address that is not one, more than MOST: each kept out, nothing else lost.
#[test]
fn the_printer_list() {
    use crate::printers::*;
    let mut l = Printers::default();
    let mut a = Printer::new("Brother HL-L2350DW", "ipp://192.168.1.40/ipp/print");
    a.paper = "na_letter_8.5x11in".into();
    a.color = false;
    a.sides = Sides::Long;
    a.quality = Quality::Draft;
    a.location = "ห้องบัญชี".into();
    assert!(l.add(a.clone()));
    let mut b = Printer::new("พิมพ์ชั้น 2\nแอบ", "ipp://[fe80::1%25eth0]/ipp/print");
    b.by_hand = true;
    assert!(l.add(b));
    assert!(!l.add(Printer::new("x", "ftp://nope")), "not an address");
    assert!(l.add(Printer::new("Brother (renamed)", &a.uri)), "the same printer: refreshed, not doubled");
    assert_eq!(l.list.len(), 2);
    assert_eq!(l.list[0].name, "Brother (renamed)");
    assert_eq!(l.list[1].name, "พิมพ์ชั้น 2แอบ", "no line break in a name");
    assert_eq!(l.default_printer().unwrap().uri, a.uri, "none chosen: the first");
    l.default = Some(l.list[1].uri.clone());
    let back = Printers::parse(&l.to_text());
    assert_eq!(back, l);
    // spoiled lines, a doubled printer, a default that is no printer's
    let t = "default = ipp://gone/ipp/print\n[printer]\nname = A\nuri = ipp://10.0.0.5/ipp/print\nsides = sideways\nquality = ultra\ngarbage\n[printer]\nname = A again\nuri = ipp://10.0.0.5/ipp/print\n[printer]\nname = no address\n";
    let p = Printers::parse(t);
    assert_eq!(p.list.len(), 1);
    assert_eq!((p.list[0].sides, p.list[0].quality, p.default.as_deref()), (Sides::One, Quality::Normal, None));
    // removing the default printer: none chosen
    l.remove(&l.list[1].uri.clone());
    assert_eq!((l.list.len(), l.default.as_deref()), (1, None));
    // never more than MOST
    let mut big = Printers::default();
    for i in 0..MOST + 5 {
        big.add(Printer::new("p", &format!("ipp://10.0.{}.{}/ipp/print", i / 250, i % 250)));
    }
    assert_eq!(big.list.len(), MOST);
    assert_eq!(Printers::parse(&big.to_text()).list.len(), MOST);
    // what people type as an address
    assert_eq!(address_from(" 192.168.1.40 ").as_deref(), Some("ipp://192.168.1.40/ipp/print"));
    assert_eq!(address_from("printer.local:8631").as_deref(), Some("ipp://printer.local:8631/ipp/print"));
    assert_eq!(address_from("http://p:631/ipp/print").as_deref(), Some("http://p:631/ipp/print"));
    assert_eq!((address_from(""), address_from("two words"), address_from("ipps://p/ipp/print")), (None, None, None));
}

/// A Get-Printer-Attributes answer read as the page shows it (RFC 8011 5.4, PWG 5100.9).
#[test]
fn what_a_printer_says() {
    use crate::ipp::*;
    use crate::printers::*;
    let kw = |n: &str, vs: &[&str]| {
        let mut a = Attr::new(KEYWORD, n, vs[0].as_bytes());
        a.values.extend(vs[1..].iter().map(|v| (KEYWORD, v.as_bytes().to_vec())));
        a
    };
    let int = |n: &str, tag: u8, vs: &[i32]| {
        let mut a = Attr::new(tag, n, &vs[0].to_be_bytes());
        a.values.extend(vs[1..].iter().map(|v| (tag, v.to_be_bytes().to_vec())));
        a
    };
    let mut res = vec![];
    for d in [300u32, 600] {
        let mut v = d.to_be_bytes().to_vec();
        v.extend(d.to_be_bytes());
        v.push(3);
        res.push((RESOLUTION, v));
    }
    let attrs = vec![
        Attr::new(TEXT, "printer-make-and-model", b"HP Color LaserJet MFP"),
        Attr::new(TEXT, "printer-location", b"office\x07"),
        int("printer-state", ENUM, &[5]),
        kw("printer-state-reasons", &["toner-low-warning", "media-empty-error"]),
        kw("marker-names", &["Black", "Cyan"]),
        kw("marker-colors", &["#000000", "#00FFFF"]),
        int("marker-levels", INTEGER, &[12, 140]),
        kw("media-supported", &["iso_a4_210x297mm", "na_letter_8.5x11in", "iso_a4_210x297mm"]),
        kw("print-color-mode-supported", &["monochrome", "color"]),
        kw("sides-supported", &["one-sided", "two-sided-long-edge", "two-sided-short-edge"]),
        int("print-quality-supported", ENUM, &[4, 5, 9]),
        kw("document-format-supported", &["application/pdf", "image/pwg-raster"]),
        Attr { name: "pwg-raster-document-resolution-supported".into(), values: res },
    ];
    let m = Message { version: (2, 0), code: 0, request_id: 1, groups: vec![(PRINTER, attrs)], data: vec![] };
    let m = Message::parse(&m.to_bytes()).unwrap();
    let s = Status::from(&m);
    assert_eq!((s.model.as_str(), s.location.as_str(), s.state), ("HP Color LaserJet MFP", "office", State::Stopped));
    assert_eq!(s.markers[1], Marker { name: "Cyan".into(), color: "#00FFFF".into(), level: 100, low: 15 }, "a level past 100 is 100");
    assert_eq!(s.media, ["iso_a4_210x297mm", "na_letter_8.5x11in"], "each paper once");
    assert!(s.color && s.raster);
    assert_eq!(s.sides, Sides::ALL);
    assert_eq!(s.qualities, [Quality::Normal, Quality::High], "9 is no quality");
    assert_eq!(s.dpi(), 300);
    assert_eq!(s.summary(false), "หยุดอยู่ · กระดาษหมด ใส่กระดาษ · หมึกใกล้หมด", "an error before a warning");
    assert_eq!(s.summary(true), "Stopped · Out of paper · Ink or toner low");
    // a printer that says almost nothing
    let bare = Status::from(&Message { version: (2, 0), code: 0, request_id: 1, groups: vec![(PRINTER, vec![])], data: vec![] });
    assert_eq!((bare.state, bare.sides.clone(), bare.qualities.clone(), bare.raster, bare.dpi()), (State::Unknown, vec![Sides::One], vec![Quality::Normal], false, 300));
    assert_eq!(reason_words("fuser-over-temp-error", false), "เครื่องแจ้งว่า fuser-over-temp");
    // the job sent takes only what the printer takes
    let mut p = Printer::new("HP", "ipp://h/ipp/print");
    p.paper = "na_legal_8.5x14in".into();
    p.sides = Sides::Short;
    p.color = false;
    p.quality = Quality::Draft;
    let job = Message::parse(&print_request(&p.uri, 3, "หน้าทดสอบ", &p, &s, vec![1, 2]).to_bytes()).unwrap();
    let names: Vec<&str> = job.groups.iter().filter(|(t, _)| *t == JOB).flat_map(|(_, a)| a.iter().map(|a| a.name.as_str())).collect();
    assert_eq!(names, ["sides", "print-color-mode"], "no legal paper, no draft here");
    assert_eq!(job.attr("print-color-mode").unwrap().text(), ["monochrome"]);
    assert_eq!(job.data, [1, 2]);
    p.paper = "iso_a4_210x297mm".into();
    p.sides = Sides::One;
    let job = print_request(&p.uri, 3, "x", &p, &bare, vec![]);
    assert_eq!(job.groups.len(), 1, "a bare printer: no job attributes at all");
}

/// Get-Jobs and Cancel-Job (RFC 8011 4.2.6, 4.3.3); paper names in words and sizes (PWG 5101.1).
#[test]
fn jobs_and_paper() {
    use crate::ipp::*;
    use crate::printers::*;
    let r = Message::parse(&jobs_request("ipp://h/ipp/print", 7).to_bytes()).unwrap();
    assert_eq!((r.code, r.attr("which-jobs").unwrap().text()[0].as_str()), (GET_JOBS, "not-completed"));
    let job = |id: i32, state: i32, name: &str| (JOB, vec![Attr::new(INTEGER, "job-id", &id.to_be_bytes()), Attr::new(NAME, "job-name", name.as_bytes()), Attr::new(ENUM, "job-state", &state.to_be_bytes())]);
    let a = Message { version: (2, 0), code: 0, request_id: 7, groups: vec![(OPERATION, vec![]), job(12, 5, "รายงาน.pdf"), job(13, 3, "x"), (JOB, vec![Attr::new(NAME, "job-name", b"no id")])], data: vec![] };
    let jobs = jobs_from(&Message::parse(&a.to_bytes()).unwrap());
    assert_eq!(jobs.iter().map(|j| (j.id, j.state_words(false))).collect::<Vec<_>>(), [(12, "กำลังพิมพ์"), (13, "รอพิมพ์")]);
    assert!(jobs[0].open());
    let c = Message::parse(&cancel_request("ipp://h/ipp/print", 8, 12).to_bytes()).unwrap();
    assert_eq!((c.code, c.attr("job-id").unwrap().int()), (CANCEL_JOB, Some(12)));
    assert_eq!(paper_words("iso_a4_210x297mm", false), "A4 (210 × 297 มม.)");
    assert_eq!(paper_words("na_letter_8.5x11in", true), "Letter (8.5 × 11 in)");
    assert_eq!(paper_words("na_index-4x6_4x6in", false), "Index-4x6 (4 × 6 นิ้ว)");
    assert_eq!(paper_words("custom", false), "custom");
    assert_eq!(paper_size("iso_a4_210x297mm"), Some((2100, 2970)));
    assert_eq!(paper_size("na_letter_8.5x11in"), Some((2159, 2794)));
    assert_eq!((paper_size("x_y_0x0mm"), paper_size("odd")), (None, None));
}

/// A printer heard on the LAN: named by its TXT `ty`, placed by `note` (Bonjour Printing 1.2).
#[test]
fn a_found_printer() {
    use crate::printers::*;
    let txt = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let p = found_printer("Brother HL-L2350DW series", "192.168.1.40", 631, &txt(&["rp=ipp/print", "ty=Brother HL-L2350DW", "note=ห้องบัญชี"]));
    assert_eq!((p.name.as_str(), p.uri.as_str(), p.location.as_str()), ("Brother HL-L2350DW", "ipp://192.168.1.40/ipp/print", "ห้องบัญชี"));
    let p = found_printer("Office printer", "printer.local", 8631, &txt(&["TY=", "note"]));
    assert_eq!((p.name.as_str(), p.uri.as_str(), p.location.as_str()), ("Office printer", "ipp://printer.local:8631/ipp/print", ""));
}

#[test]
fn what_the_fuzzer_found() {
    // a marker colour with bytes after '#' that are not ASCII once cut a character and panicked
    // (phai-fuzz ipp-reply, 2026-12-11): every kept input reads without a panic
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fuzz");
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let b = std::fs::read(e.path()).unwrap();
        if let Ok(m) = crate::ipp::Message::parse(&b) {
            let s = crate::printers::Status::from(&m);
            assert!(s.markers.iter().all(|k| k.color.is_empty() || (k.color.starts_with('#') && k.color[1..].chars().all(|c| c.is_ascii_hexdigit()))), "{:?}", e.path());
        }
    }
}
