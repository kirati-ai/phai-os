//! Stage 2's tests: SDP, ATT, HIDP's struct, uhid's events and sockaddr_l2 against the layouts the
//! Core Specification, the HID Profile and the kernel's headers give (each vector written out by
//! hand, not made by the encoder it checks); HID over GATT against a small ATT server that answers
//! as Vol 3 Part F/G says; the input devices' life (pairing, restarts, drops, storms, a lost
//! pairing, an adapter gone, two keyboards) through Core's own events; the control socket's
//! protocol and its bounds.

use crate::att::{self, Pdu, Request as AttRequest};
use crate::control::{self, Client, Refused, Req};
use crate::core::Event;
use crate::daemon::Daemon;
use crate::hid::{self, backoff, HidCache, InputState, Io, LinkKind};
use crate::hogp::{Hogp, HogpEvent};
use crate::keys::{LinkKey, Record, Store};
use crate::mgmt::{ev, op, packet};
use crate::sdp::{self, Element, Step, Uuid};
use crate::tests::*;
use crate::*;
use std::path::PathBuf;

// ---- SDP ----

#[test]
fn sdp_data_elements_read_as_vol3_part_b_lays_them_out() {
    let d = |b: &[u8]| sdp::decode(b).map(|(e, n)| (e, n));
    assert_eq!(d(&[0x08, 0x2A]), Ok((Element::Uint(42, 1), 2)));
    assert_eq!(d(&[0x09, 0x01, 0x00]), Ok((Element::Uint(256, 2), 3)));
    assert_eq!(d(&[0x0A, 0x00, 0x00, 0x01, 0x00]), Ok((Element::Uint(256, 4), 5)));
    assert_eq!(d(&[0x10, 0xFF]), Ok((Element::Int(-1, 1), 2)));
    assert_eq!(d(&[0x11, 0xFF, 0xFE]), Ok((Element::Int(-2, 2), 3)));
    assert_eq!(d(&[0x19, 0x11, 0x24]), Ok((Element::Uuid(Uuid::U16(0x1124)), 3)));
    assert_eq!(d(&[0x1A, 0x00, 0x00, 0x11, 0x24]), Ok((Element::Uuid(Uuid::U32(0x1124)), 5)));
    let mut long = vec![0x1C, 0x00, 0x00, 0x11, 0x24];
    long.extend_from_slice(&[0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB]);
    let (e, n) = sdp::decode(&long).unwrap();
    assert_eq!(n, 17);
    let Element::Uuid(u) = e else { panic!() };
    assert_eq!(u.short(), Some(0x1124), "a 128-bit UUID on the Base UUID is the short one");
    assert_eq!(d(&[0x25, 0x03, b'a', b'b', b'c']), Ok((Element::Text(b"abc".to_vec()), 5)));
    assert_eq!(d(&[0x26, 0x00, 0x01, b'x']), Ok((Element::Text(b"x".to_vec()), 4)), "16-bit length");
    assert_eq!(d(&[0x28, 0x01]), Ok((Element::Bool(true), 2)));
    assert_eq!(d(&[0x00]), Ok((Element::Nil, 1)));
    assert_eq!(d(&[0x35, 0x03, 0x19, 0x01, 0x00]), Ok((Element::Seq(vec![Element::Uuid(Uuid::U16(0x0100))]), 5)));
    assert_eq!(d(&[0x3D, 0x02, 0x08, 0x01]), Ok((Element::Alt(vec![Element::Uint(1, 1)]), 4)));
    assert_eq!(d(&[0x45, 0x01, b'u']), Ok((Element::Url(b"u".to_vec()), 3)));

    // what does not read is refused, never trusted
    for bad in [
        &[][..],
        &[0x35, 0x05, 0x19, 0x01][..],            // a sequence longer than its data
        &[0x1B, 0, 0, 0, 0, 0, 0, 0, 0][..],     // an 8-byte UUID
        &[0x26, 0x00][..],                       // a length cut short
        &[0x48][..],                             // type 9: none
        &[0x01, 0x00][..],                       // nil with a size
        &[0x29, 0x00, 0x01][..],                 // a 2-byte boolean
        &[0x25][..],                             // a string without its length
        &[0x27, 0xFF, 0xFF, 0xFF, 0xFF][..],     // 4 GiB of nothing
    ] {
        assert!(sdp::decode(bad).is_err(), "{bad:02x?}");
    }
    let mut deep = vec![];
    for _ in 0..40 {
        deep.splice(0..0, [0x35, deep.len() as u8]);
    }
    assert!(sdp::decode(&deep).is_err(), "nesting deeper than MAX_DEPTH is refused");
}

#[test]
fn sdp_elements_written_and_read_back() {
    let rd = [0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0xC0];
    let e = Element::Seq(vec![Element::Uint(0x0206, 2), Element::Seq(vec![Element::Seq(vec![Element::Uint(0x22, 1), Element::Text(rd.to_vec())])])]);
    let mut b = vec![];
    sdp::encode(&e, &mut b);
    assert_eq!(b, [0x35, 0x12, 0x09, 0x02, 0x06, 0x35, 0x0D, 0x35, 0x0B, 0x08, 0x22, 0x25, 0x07, 0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0xC0]);
    assert_eq!(sdp::decode(&b), Ok((e, b.len())));
    let mut b = vec![];
    sdp::encode(&Element::Text(vec![b'x'; 300]), &mut b);
    assert_eq!(&b[..3], &[0x26, 0x01, 0x2C], "300 bytes take the 16-bit length");
}

#[test]
fn sdp_request_laid_out_as_service_search_attribute_request() {
    let r = sdp::search_attr_request(1, &[Uuid::U16(0x1124)], 640, sdp::HID_ATTRS, &[]);
    assert_eq!(
        r,
        [
            0x06, 0x00, 0x01, 0x00, 0x12, // PDU, transaction 1, 18 bytes
            0x35, 0x03, 0x19, 0x11, 0x24, // the HID service class
            0x02, 0x80, // at most 640 bytes per reply
            0x35, 0x08, 0x09, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x02, 0x0E, // 0x0100, 0x0201-0x020E
            0x00, // no continuation
        ]
    );
    let r = sdp::search_attr_request(2, &[Uuid::U16(0x1200)], 640, sdp::PNP_ATTRS, &[0xAA, 0xBB]);
    assert_eq!(&r[r.len() - 3..], &[0x02, 0xAA, 0xBB], "the continuation state goes back as it came");
}

/// A keyboard's HID record as a device sends it (HID Profile 1.1 5.3), every length counted by
/// hand: ServiceName "Mouse", parser 0x0111, subclass 0x80, country 0x21, virtual cable yes,
/// reconnect-initiate no, a 7-byte report descriptor, boot device yes.
pub(crate) const RD: [u8; 7] = [0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0xC0];
pub(crate) fn hid_lists() -> Vec<u8> {
    vec![
        0x35, 0x3D, 0x35, 0x3B, // the lists, one record of 59 bytes
        0x09, 0x01, 0x00, 0x25, 0x05, b'M', b'o', b'u', b's', b'e', // ServiceName
        0x09, 0x02, 0x01, 0x09, 0x01, 0x11, // HIDParserVersion
        0x09, 0x02, 0x02, 0x08, 0x80, // HIDDeviceSubclass
        0x09, 0x02, 0x03, 0x08, 0x21, // HIDCountryCode
        0x09, 0x02, 0x04, 0x28, 0x01, // HIDVirtualCable
        0x09, 0x02, 0x05, 0x28, 0x00, // HIDReconnectInitiate: no (the host pages it)
        0x09, 0x02, 0x06, 0x35, 0x0D, 0x35, 0x0B, 0x08, 0x22, 0x25, 0x07, 0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0xC0, // HIDDescriptorList
        0x09, 0x02, 0x0E, 0x28, 0x01, // HIDBootDevice
    ]
}

/// The Device ID record: vendor 0x046D (source 2, USB), product 0xB01A, version 0x0100.
pub(crate) fn pnp_lists() -> Vec<u8> {
    vec![
        0x35, 0x1A, 0x35, 0x18, //
        0x09, 0x02, 0x01, 0x09, 0x04, 0x6D, //
        0x09, 0x02, 0x02, 0x09, 0xB0, 0x1A, //
        0x09, 0x02, 0x03, 0x09, 0x01, 0x00, //
        0x09, 0x02, 0x05, 0x09, 0x00, 0x02,
    ]
}

/// A ServiceSearchAttributeResponse written out: header, count, the bytes, continuation.
pub(crate) fn sdp_rsp(tid: u16, part: &[u8], cont: &[u8]) -> Vec<u8> {
    let plen = 2 + part.len() + 1 + cont.len();
    let mut v = vec![0x07, (tid >> 8) as u8, tid as u8, (plen >> 8) as u8, plen as u8, (part.len() >> 8) as u8, part.len() as u8];
    v.extend_from_slice(part);
    v.push(cont.len() as u8);
    v.extend_from_slice(cont);
    v
}

fn tid_of(req: &[u8]) -> u16 {
    u16::from_be_bytes([req[1], req[2]])
}

#[test]
fn sdp_query_follows_continuations_and_reads_the_hid_record() {
    let full = hid_lists();
    assert_eq!(full.len(), 63);
    let mut q = sdp::Query::new(1, sdp::HID_SERVICE, sdp::HID_ATTRS);
    let first = q.first();
    assert_eq!(tid_of(&first), 1);
    let Ok(Step::More(next)) = q.answer(&sdp_rsp(1, &full[..30], &[0x01, 0xAA])) else { panic!("a continuation asks for more") };
    assert_eq!(tid_of(&next), 2);
    assert_eq!(&next[next.len() - 3..], &[0x02, 0x01, 0xAA]);
    let Ok(Step::Done(recs)) = q.answer(&sdp_rsp(2, &full[30..], &[])) else { panic!("the last part ends it") };
    let r = sdp::hid_record(&recs).unwrap();
    assert_eq!(r.descriptor, RD);
    assert_eq!((r.parser, r.subclass, r.country), (0x0111, 0x80, 0x21));
    assert!(r.virtual_cable && !r.reconnect_initiate && r.boot_device && !r.normally_connectable);
    assert_eq!(r.name.as_deref(), Some("Mouse"));

    let recs = sdp::records(&pnp_lists()).unwrap();
    assert_eq!(sdp::pnp_record(&recs), Some(sdp::Pnp { source: 2, vendor: 0x046D, product: 0xB01A, version: 0x0100 }));
}

#[test]
fn sdp_replies_that_cannot_be_trusted_end_the_query() {
    let mut q = sdp::Query::new(7, sdp::HID_SERVICE, sdp::HID_ATTRS);
    q.first();
    assert!(q.answer(&sdp_rsp(8, &hid_lists(), &[])).is_err(), "another transaction's reply");
    q.first();
    assert_eq!(q.answer(&[0x01, 0x00, 0x07, 0x00, 0x02, 0x00, 0x03]), Err("SDP error 0x0003".into()));
    q.first();
    let mut long = sdp_rsp(7, &[0x35], &[0; 17]);
    long[4] = (long.len() - 5) as u8;
    assert!(q.answer(&long).is_err(), "a continuation state longer than 16");
    q.first();
    let mut bad_len = sdp_rsp(7, &hid_lists(), &[]);
    bad_len[4] += 1;
    assert!(q.answer(&bad_len).is_err(), "a length that is not the packet's");
    // a device that never stops continuing
    let mut q = sdp::Query::new(1, sdp::HID_SERVICE, sdp::HID_ATTRS);
    q.first();
    let mut tid = 1;
    let mut ended = false;
    for _ in 0..100 {
        match q.answer(&sdp_rsp(tid, &[0x35], &[1])) {
            Ok(Step::More(r)) => tid = tid_of(&r),
            Err(_) => {
                ended = true;
                break;
            }
            Ok(Step::Done(_)) => panic!(),
        }
    }
    assert!(ended, "continuations are bounded");
    // no descriptor, and one too large for the kernel
    let none = sdp::records(&[0x35, 0x08, 0x35, 0x06, 0x09, 0x02, 0x01, 0x09, 0x01, 0x11]).unwrap();
    assert!(sdp::hid_record(&none).is_err());
    let mut big = vec![];
    let rd = Element::Text(vec![0; 5000]);
    sdp::encode(&Element::Seq(vec![Element::Seq(vec![Element::Uint(0x0206, 2), Element::Seq(vec![Element::Seq(vec![Element::Uint(0x22, 1), rd])])])]), &mut big);
    assert!(sdp::hid_record(&sdp::records(&big).unwrap()).is_err());
}

// ---- HIDP, sockaddr_l2, uhid ----

#[test]
fn hidp_ioctls_and_struct_laid_out_as_the_kernel_declares_them() {
    assert_eq!(hidp::HIDPCONNADD, 0x4004_48C8);
    assert_eq!(hidp::HIDPCONNDEL, 0x4004_48C9);
    assert_eq!(hidp::HIDPGETCONNLIST, 0x8004_48D2);
    assert_eq!(hidp::HIDPGETCONNINFO, 0x8004_48D3);
    assert_eq!(hidp::layout(8), hidp::Layout { rd_data: 16, country: 24, name: 40, size: 168 });
    assert_eq!(hidp::layout(4), hidp::Layout { rd_data: 12, country: 16, name: 32, size: 160 });
    let req = hidp::ConnAdd { ctrl_sock: 5, intr_sock: 6, parser: 0x0111, descriptor: RD.to_vec(), country: 0x21, subclass: 0x80, vendor: 0x046D, product: 0xB01A, version: 0x0100, flags: 0, idle_to: 0, name: "Mouse".into() };
    let b = req.encode(0x1122_3344_5566_7788, 8);
    assert_eq!(b.len(), 168);
    if cfg!(target_endian = "little") {
        assert_eq!(&b[..12], &[5, 0, 0, 0, 6, 0, 0, 0, 0x11, 0x01, 7, 0]);
        assert_eq!(&b[12..16], &[0; 4], "padding before the pointer");
        assert_eq!(&b[16..24], &[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
        assert_eq!(&b[24..40], &[0x21, 0x80, 0x6D, 0x04, 0x1A, 0xB0, 0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&b[40..46], b"Mouse\0");
    }
    // a long Thai name fits with its NUL, cut between letters
    let long = hidp::ConnAdd { name: "คีย์บอร์ด".repeat(20), ..req.clone() };
    let b = long.encode(0, 8);
    let name = &b[40..168];
    let end = name.iter().position(|&x| x == 0).unwrap();
    assert!(end <= 127);
    assert!(std::str::from_utf8(&name[..end]).is_ok());
    assert_eq!(long.encode(0, 4).len(), 160);
}

#[test]
fn sockaddr_l2_laid_out_as_l2cap_h_declares_it() {
    let b = hidp::sockaddr_l2(0x0011, dev(), 0, 0);
    if cfg!(target_endian = "little") {
        assert_eq!(b, [31, 0, 0x11, 0x00, 0x13, 0x71, 0xDA, 0x7D, 0x1A, 0x00, 0, 0, 0, 0]);
    }
    let le = hidp::sockaddr_l2(0, dev(), 4, 2);
    assert_eq!(&le[10..13], &[0x04, 0x00, 0x02], "ATT's CID 4, LE random");
    assert_eq!(hidp::parse_sockaddr_l2(&b), Some((0x11, dev(), 0, 0)));
    assert_eq!(hidp::parse_sockaddr_l2(&b[..10]), None);
}

#[test]
fn uhid_events_laid_out_as_uhid_h_declares_them() {
    assert_eq!(uhid::EVENT_LEN, 4376);
    let c = uhid::Create { name: "Mouse".into(), phys: "06:05:04:03:02:01".into(), uniq: "00:1a:7d:da:71:13".into(), vendor: 0x046D, product: 0xB01A, version: 0x0100, country: 0x21, descriptor: RD.to_vec() };
    let b = c.encode().unwrap();
    assert_eq!(b.len(), 280 + RD.len());
    if cfg!(target_endian = "little") {
        assert_eq!(&b[0..4], &[11, 0, 0, 0], "UHID_CREATE2");
        assert_eq!(&b[4..10], b"Mouse\0");
        assert_eq!(&b[132..149], b"06:05:04:03:02:01");
        assert_eq!(&b[196..213], b"00:1a:7d:da:71:13");
        assert_eq!(&b[260..280], &[7, 0, 0x05, 0, 0x6D, 0x04, 0, 0, 0x1A, 0xB0, 0, 0, 0x00, 0x01, 0, 0, 0x21, 0, 0, 0]);
        assert_eq!(&b[280..], &RD);
        assert_eq!(uhid::input2(&[1, 2, 3]), [12, 0, 0, 0, 3, 0, 1, 2, 3]);
        assert_eq!(uhid::destroy(), [1, 0, 0, 0]);
        assert_eq!(uhid::get_report_reply(7, 0, &[9]), [10, 0, 0, 0, 7, 0, 0, 0, 0, 0, 1, 0, 9]);
        assert_eq!(uhid::get_report_reply(7, 5, &[9]), [10, 0, 0, 0, 7, 0, 0, 0, 5, 0, 0, 0], "no data with an error");
        assert_eq!(uhid::set_report_reply(7, 5), [14, 0, 0, 0, 7, 0, 0, 0, 5, 0]);

        assert_eq!(uhid::decode(&[2, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0]), Ok(uhid::Event::Start { flags: uhid::NUMBERED_INPUT }));
        let mut out = vec![0u8; uhid::EVENT_LEN];
        out[0] = 6;
        out[4] = 0x01;
        out[5] = 0x02;
        out[4100] = 2;
        out[4102] = uhid::OUTPUT_REPORT;
        assert_eq!(uhid::decode(&out), Ok(uhid::Event::Output { data: vec![1, 2], rtype: 1 }));
        out[4100] = 0x88;
        out[4101] = 0x13; // 5000
        assert!(uhid::decode(&out).is_err(), "a size past UHID_DATA_MAX");
        assert_eq!(uhid::decode(&[9, 0, 0, 0, 0x2A, 0, 0, 0, 3, 0]), Ok(uhid::Event::GetReport { id: 42, rnum: 3, rtype: 0 }));
        assert_eq!(uhid::decode(&[13, 0, 0, 0, 1, 0, 0, 0, 2, 1, 2, 0, 2, 9]), Ok(uhid::Event::SetReport { id: 1, rnum: 2, rtype: 1, data: vec![2, 9] }));
        assert!(uhid::decode(&[13, 0, 0, 0, 1, 0, 0, 0, 2, 1, 9, 0, 2]).is_err(), "a size past what was read");
        assert!(uhid::decode(&[6, 0]).is_err());
    }
    assert!(uhid::Create { descriptor: vec![], ..c.clone() }.encode().is_err());
    assert!(uhid::Create { descriptor: vec![0; 4097], ..c }.encode().is_err());
}

#[test]
fn report_descriptors_walked_item_by_item() {
    let d = uhid::check_descriptor(&[0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0xC0]).unwrap();
    assert_eq!(d, uhid::Descriptor { numbered: true, items: 5 });
    assert_eq!(uhid::check_descriptor(&RD).unwrap(), uhid::Descriptor { numbered: false, items: 4 });
    assert_eq!(uhid::check_descriptor(&[0xFE, 0x02, 0x10, 0xAA, 0xBB]).unwrap().items, 1, "a long item");
    assert_eq!(uhid::check_descriptor(&[0x87, 1, 0, 0, 0]).unwrap().numbered, true, "a 4-byte Report ID");
    for bad in [&[][..], &[0x05][..], &[0x27, 1, 2, 3][..], &[0xFE, 0x05, 0x01][..], &[0xFE][..]] {
        assert!(uhid::check_descriptor(bad).is_err(), "{bad:02x?}");
    }
    assert!(uhid::check_descriptor(&[0xC0; 4097]).is_err(), "larger than the kernel takes");
}

// ---- ATT ----

#[test]
fn att_requests_laid_out_as_vol3_part_f_says() {
    assert_eq!(AttRequest::ExchangeMtu(247).encode(), [0x02, 0xF7, 0x00]);
    assert_eq!(AttRequest::ReadByGroupType { start: 1, end: 0xFFFF, uuid: att::Uuid::U16(0x2800) }.encode(), [0x10, 0x01, 0x00, 0xFF, 0xFF, 0x00, 0x28]);
    assert_eq!(AttRequest::ReadByType { start: 1, end: 5, uuid: att::Uuid::U16(0x2803) }.encode(), [0x08, 0x01, 0x00, 0x05, 0x00, 0x03, 0x28]);
    assert_eq!(AttRequest::FindInformation { start: 4, end: 6 }.encode(), [0x04, 0x04, 0x00, 0x06, 0x00]);
    assert_eq!(AttRequest::Read(0x2A).encode(), [0x0A, 0x2A, 0x00]);
    assert_eq!(AttRequest::ReadBlob { handle: 0x2A, offset: 22 }.encode(), [0x0C, 0x2A, 0x00, 0x16, 0x00]);
    assert_eq!(AttRequest::Write { handle: 0x10, value: vec![1, 0] }.encode(), [0x12, 0x10, 0x00, 0x01, 0x00]);
    assert_eq!(AttRequest::WriteCommand { handle: 0x12, value: vec![2] }.encode(), [0x52, 0x12, 0x00, 0x02]);
    assert_eq!(AttRequest::Confirm.encode(), [0x1E]);
}

#[test]
fn att_replies_read_and_broken_ones_refused() {
    assert_eq!(att::decode(&[0x01, 0x0A, 0x05, 0x00, 0x0A]), Ok(Pdu::Error { request: 0x0A, handle: 5, code: 0x0A }));
    assert_eq!(att::decode(&[0x03, 0x17, 0x00]), Ok(Pdu::Mtu(23)));
    assert_eq!(
        att::decode(&[0x05, 0x01, 0x05, 0x00, 0x02, 0x29, 0x06, 0x00, 0x08, 0x29]),
        Ok(Pdu::Information(vec![(5, att::Uuid::U16(0x2902)), (6, att::Uuid::U16(0x2908))]))
    );
    assert_eq!(att::decode(&[0x11, 0x06, 0x01, 0x00, 0x05, 0x00, 0x12, 0x18]), Ok(Pdu::ByGroup(vec![(1, 5, vec![0x12, 0x18])])));
    assert_eq!(att::decode(&[0x09, 0x07, 0x02, 0x00, 0x12, 0x03, 0x00, 0x4D, 0x2A]), Ok(Pdu::ByType(vec![(2, vec![0x12, 0x03, 0x00, 0x4D, 0x2A])])));
    assert_eq!(att::decode(&[0x1B, 0x2A, 0x00, 0x01, 0x02]), Ok(Pdu::Notify { handle: 0x2A, value: vec![1, 2] }));
    assert_eq!(att::decode(&[0x1D, 0x2A, 0x00]), Ok(Pdu::Indicate { handle: 0x2A, value: vec![] }));
    assert_eq!(att::decode(&[0x02, 0x00, 0x02]), Ok(Pdu::Request { opcode: 0x02, body: vec![0x00, 0x02] }));
    assert_eq!(att::decode(&[0x52, 0x01, 0x00]), Ok(Pdu::Command(0x52)));
    assert_eq!(att::decode(&[0x1E]), Ok(Pdu::Unexpected(0x1E)));
    assert_eq!(att::decode(&[0x07, 0x01, 0x00]), Ok(Pdu::Unexpected(0x07)));
    for bad in [&[][..], &[0x01, 0x0A][..], &[0x11, 0x06, 1, 0, 5, 0, 0x12][..], &[0x11, 0x02, 1, 0][..], &[0x05, 0x03, 1, 0, 2, 0x29][..], &[0x1B, 0x01][..], &[0x09][..]] {
        assert!(att::decode(bad).is_err(), "{bad:02x?}");
    }
    // a device's own questions answered as a client without attributes answers them
    assert_eq!(att::answer_request(att::op::MTU_REQ, &[0x00, 0x02], 247), [0x03, 0xF7, 0x00]);
    assert_eq!(att::answer_request(att::op::READ_BY_GROUP_REQ, &[0x01, 0x00, 0xFF, 0xFF, 0x00, 0x28], 247), [0x01, 0x10, 0x01, 0x00, 0x0A]);
    assert_eq!(att::answer_request(att::op::READ_REQ, &[0x05, 0x00], 247), [0x01, 0x0A, 0x05, 0x00, 0x01]);
    assert_eq!(att::answer_request(0x22, &[], 247), [0x01, 0x22, 0x00, 0x00, 0x06]);
    let base = att::Uuid::U128([0xFB, 0x34, 0x9B, 0x5F, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00, 0x12, 0x18, 0x00, 0x00]);
    assert!(base.is(0x1812));
    let c = att::Characteristic::parse(3, &[0x1A, 0x04, 0x00, 0x4D, 0x2A]).unwrap();
    assert_eq!((c.props, c.value, c.uuid.short()), (0x1A, 4, Some(0x2A4D)));
    assert!(att::Characteristic::parse(3, &[0x1A, 0x04, 0x00, 0x4D]).is_none());
}

// ---- HID over GATT, against an ATT server ----

/// A GATT server's attributes, answered as Vol 3 Part F 3.4 says (the reference for the client).
pub(crate) struct Server {
    attrs: Vec<(u16, u16, Vec<u8>)>,
    mtu: usize,
    pub writes: Vec<(u16, Vec<u8>, bool)>,
    /// Reads of this handle refused this many times with this code.
    refuse: Option<(u16, u32, u8)>,
    pub silent: bool,
}

/// A 63-byte keyboard Report Map with Report ID 1 (HID 1.11 appendix B.1 with an ID).
pub(crate) fn kbd_map() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65,
        0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0xC0,
    ]
}

/// A mouse's map, no Report IDs (three buttons, X, Y).
pub(crate) fn mouse_map() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31,
        0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0xC0,
    ]
}

impl Server {
    /// A keyboard: GAP, Battery (87 %), HID (info, map, an input report ID 1, an output report
    /// ID 1, protocol mode), Device Information (PnP ID 0x046D:0xB01A).
    pub(crate) fn keyboard() -> Server {
        let a = vec![
            (1, 0x2800, vec![0x00, 0x18]),
            (2, 0x2803, vec![0x02, 0x03, 0x00, 0x00, 0x2A]),
            (3, 0x2A00, b"Kbd".to_vec()),
            (4, 0x2800, vec![0x0F, 0x18]),
            (5, 0x2803, vec![0x12, 0x06, 0x00, 0x19, 0x2A]),
            (6, 0x2A19, vec![87]),
            (7, 0x2902, vec![0, 0]),
            (8, 0x2800, vec![0x12, 0x18]),
            (9, 0x2803, vec![0x02, 0x0A, 0x00, 0x4A, 0x2A]),
            (10, 0x2A4A, vec![0x11, 0x01, 0x00, 0x03]),
            (11, 0x2803, vec![0x02, 0x0C, 0x00, 0x4B, 0x2A]),
            (12, 0x2A4B, kbd_map()),
            (13, 0x2803, vec![0x12, 0x0E, 0x00, 0x4D, 0x2A]),
            (14, 0x2A4D, vec![0; 8]),
            (15, 0x2902, vec![0, 0]),
            (16, 0x2908, vec![0x01, 0x01]),
            (17, 0x2803, vec![0x0E, 0x12, 0x00, 0x4D, 0x2A]),
            (18, 0x2A4D, vec![0]),
            (19, 0x2908, vec![0x01, 0x02]),
            (20, 0x2803, vec![0x04, 0x15, 0x00, 0x4E, 0x2A]),
            (21, 0x2A4E, vec![0x01]),
            (22, 0x2800, vec![0x0A, 0x18]),
            (23, 0x2803, vec![0x02, 0x18, 0x00, 0x50, 0x2A]),
            (24, 0x2A50, vec![0x02, 0x6D, 0x04, 0x1A, 0xB0, 0x01, 0x00]),
        ];
        Server { attrs: a, mtu: 23, writes: vec![], refuse: None, silent: false }
    }

    /// A mouse: one HID service, its map and one input report (ID 0).
    pub(crate) fn mouse() -> Server {
        let a = vec![
            (1, 0x2800, vec![0x12, 0x18]),
            (2, 0x2803, vec![0x02, 0x03, 0x00, 0x4B, 0x2A]),
            (3, 0x2A4B, mouse_map()),
            (4, 0x2803, vec![0x12, 0x05, 0x00, 0x4D, 0x2A]),
            (5, 0x2A4D, vec![0, 0, 0]),
            (6, 0x2902, vec![0, 0]),
            (7, 0x2908, vec![0x00, 0x01]),
        ];
        Server { attrs: a, mtu: 23, writes: vec![], refuse: None, silent: false }
    }

    fn err(op: u8, h: u16, code: u8) -> Option<Vec<u8>> {
        Some(vec![0x01, op, h as u8, (h >> 8) as u8, code])
    }

    pub(crate) fn answer(&mut self, q: &[u8]) -> Option<Vec<u8>> {
        if self.silent {
            return None;
        }
        let le = |i: usize| u16::from_le_bytes([q[i], q[i + 1]]);
        let o = q[0];
        let find = |h: u16| self.attrs.iter().position(|a| a.0 == h);
        match o {
            0x02 => Some(vec![0x03, self.mtu as u8, (self.mtu >> 8) as u8]),
            0x10 => {
                let (s, e) = (le(1), le(3));
                let starts: Vec<u16> = self.attrs.iter().filter(|a| a.1 == 0x2800).map(|a| a.0).collect();
                let mut out = vec![0x11, 6];
                for (k, &h) in starts.iter().enumerate().filter(|(_, h)| **h >= s && **h <= e) {
                    let end = starts.get(k + 1).map_or(0xFFFF, |n| n - 1);
                    if out.len() + 6 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&h.to_le_bytes());
                    out.extend_from_slice(&end.to_le_bytes());
                    out.extend_from_slice(&self.attrs[find(h).unwrap()].2);
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x08 => {
                let (s, e, t) = (le(1), le(3), le(5));
                let mut out = vec![0x09, 7];
                for a in self.attrs.iter().filter(|a| a.0 >= s && a.0 <= e && a.1 == t) {
                    if out.len() + 7 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&a.0.to_le_bytes());
                    out.extend_from_slice(&a.2);
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x04 => {
                let (s, e) = (le(1), le(3));
                let mut out = vec![0x05, 0x01];
                for a in self.attrs.iter().filter(|a| a.0 >= s && a.0 <= e) {
                    if out.len() + 4 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&a.0.to_le_bytes());
                    out.extend_from_slice(&a.1.to_le_bytes());
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x0A | 0x0C => {
                let h = le(1);
                if let Some((rh, n, code)) = self.refuse {
                    if rh == h && n > 0 {
                        self.refuse = Some((rh, n - 1, code));
                        return Server::err(o, h, code);
                    }
                }
                let Some(i) = find(h) else { return Server::err(o, h, 0x01) };
                let v = &self.attrs[i].2;
                let off = if o == 0x0C { le(3) as usize } else { 0 };
                if off > v.len() {
                    return Server::err(o, h, 0x07);
                }
                let mut out = vec![o + 1];
                out.extend_from_slice(&v[off..(off + self.mtu - 1).min(v.len())]);
                Some(out)
            }
            0x12 | 0x52 => {
                self.writes.push((le(1), q[3..].to_vec(), o == 0x52));
                (o == 0x12).then(|| vec![0x13])
            }
            0x1E => None,
            _ => Server::err(o, 0, 0x06),
        }
    }
}

/// Requests sent and answered until nothing is left to send.
fn converse(h: &mut Hogp, s: &mut Server, now: u64) {
    for _ in 0..10_000 {
        let Some(p) = h.pop_out() else { return };
        if let Some(r) = s.answer(&p) {
            h.input(&r, now);
        }
    }
    panic!("the conversation does not end");
}

#[test]
fn hid_over_gatt_discovers_reads_and_turns_on_reports() {
    let mut s = Server::keyboard();
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    let ev = h.take_events();
    assert!(ev.contains(&HogpEvent::Ready), "{ev:?}");
    assert!(ev.contains(&HogpEvent::Battery(87)));
    assert_eq!(h.mtu, 23);
    let svc = &h.services()[0];
    assert_eq!(svc.map, kbd_map(), "a 63-byte map read whole by Read Blob at MTU 23");
    assert!(svc.numbered);
    assert_eq!(svc.country, 0);
    let input = svc.reports.iter().find(|r| r.kind == hogp::REPORT_INPUT).unwrap();
    assert_eq!((input.handle, input.id, input.ccc, input.enabled), (14, 1, Some(15), true));
    assert!(svc.reports.iter().any(|r| r.kind == hogp::REPORT_OUTPUT && r.id == 1 && r.handle == 18));
    assert_eq!(h.pnp, Some(hogp::Pnp { source: 2, vendor: 0x046D, product: 0xB01A, version: 1 }));
    assert!(s.writes.contains(&(21, vec![1], true)), "Report Protocol, without an answer");
    assert!(s.writes.contains(&(15, vec![1, 0], false)), "the input report's notifications on");
    assert!(s.writes.contains(&(7, vec![1, 0], false)), "the battery's too");

    // a key: its Report ID put first
    h.input(&[0x1B, 0x0E, 0x00, 0x00, 0x00, 0x04, 0, 0, 0, 0, 0], 2);
    assert_eq!(h.take_events(), [HogpEvent::Input { svc: 0, data: vec![1, 0, 0, 4, 0, 0, 0, 0, 0] }]);
    h.input(&[0x1B, 0x06, 0x00, 50], 2);
    assert_eq!(h.take_events(), [HogpEvent::Battery(50)]);
    // the lights: a write without an answer to the output report
    assert!(h.output(0, 1, uhid::OUTPUT_REPORT, vec![0x02], 3));
    assert_eq!(h.pop_out(), Some(vec![0x52, 0x12, 0x00, 0x02]));
    assert!(!h.output(0, 9, uhid::OUTPUT_REPORT, vec![0x02], 3), "no such report");
    // the kernel's GET_REPORT: read, ID first
    assert!(h.get_report(0, 77, 1, uhid::INPUT_REPORT, 4));
    converse(&mut h, &mut s, 4);
    assert_eq!(h.take_events(), [HogpEvent::Reply { svc: 0, id: 77, err: 0, data: Some(vec![1, 0, 0, 0, 0, 0, 0, 0, 0]) }]);
    assert!(h.set_report(0, 78, 1, uhid::OUTPUT_REPORT, vec![3], 5));
    converse(&mut h, &mut s, 5);
    assert_eq!(h.take_events(), [HogpEvent::Reply { svc: 0, id: 78, err: 0, data: None }]);
    // the device asks this side's MTU: answered, the smaller one kept
    h.input(&[0x02, 0x40, 0x00], 6);
    assert_eq!(h.pop_out(), Some(vec![0x03, 0xF7, 0x00]));
    assert_eq!(h.mtu, 64);
    // a device's search of this side: nothing here
    h.input(&[0x10, 0x01, 0x00, 0xFF, 0xFF, 0x00, 0x28], 6);
    assert_eq!(h.pop_out(), Some(vec![0x01, 0x10, 0x01, 0x00, 0x0A]));
    // an indication is confirmed
    h.input(&[0x1D, 0x0E, 0x00, 0, 0, 0, 0, 0, 0, 0, 0], 7);
    assert_eq!(h.pop_out(), Some(vec![0x1E]));
}

#[test]
fn hid_over_gatt_without_report_ids_and_notifications_before_ready_dropped() {
    let mut s = Server::mouse();
    let mut h = Hogp::new(0);
    // a notification while discovery runs is not an input report yet
    h.input(&[0x1B, 0x05, 0x00, 1, 2, 3], 0);
    assert_eq!(h.early, 1);
    converse(&mut h, &mut s, 1);
    assert!(h.ready());
    h.take_events();
    assert!(!h.services()[0].numbered);
    h.input(&[0x1B, 0x05, 0x00, 1, 2, 3], 2);
    assert_eq!(h.take_events(), [HogpEvent::Input { svc: 0, data: vec![1, 2, 3] }]);
    // a notification of a handle that is not an input report is nothing
    h.input(&[0x1B, 0x03, 0x00, 1], 2);
    assert!(h.take_events().is_empty());
}

#[test]
fn hid_over_gatt_asks_for_encryption_once_then_calls_the_pairing_lost() {
    let mut s = Server::keyboard();
    s.refuse = Some((12, 1, att::err::INSUFFICIENT_ENCRYPTION));
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    assert_eq!(h.take_events().first(), Some(&HogpEvent::Elevate { mitm: false }));
    assert!(h.pop_out().is_none(), "the request waits for the link to be encrypted");
    assert_eq!(h.next_deadline(), Some(1 + hogp::SECURITY_RETRY));
    h.tick(1 + hogp::SECURITY_RETRY);
    converse(&mut h, &mut s, 600);
    assert!(h.ready(), "asked again after the wait, it reads");

    let mut s = Server::keyboard();
    s.refuse = Some((12, 5, att::err::INSUFFICIENT_AUTHENTICATION));
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    assert_eq!(h.take_events(), [HogpEvent::Elevate { mitm: true }]);
    h.tick(1000);
    converse(&mut h, &mut s, 1000);
    let ev = h.take_events();
    assert!(matches!(ev.last(), Some(HogpEvent::Failed { lost: true, .. })), "{ev:?}");
}

#[test]
fn hid_over_gatt_ends_what_cannot_be_trusted() {
    // no answer for 30 s
    let mut s = Server::keyboard();
    s.silent = true;
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 0);
    assert_eq!(h.next_deadline(), Some(att::TIMEOUT));
    h.tick(att::TIMEOUT - 1);
    assert!(!h.failed());
    h.tick(att::TIMEOUT);
    assert!(matches!(h.take_events().last(), Some(HogpEvent::Failed { lost: false, .. })));

    // a reply of the wrong kind
    let mut h = Hogp::new(0);
    h.pop_out();
    h.input(&[0x13], 1);
    assert!(h.failed());

    // a map larger than the kernel takes
    let mut s = Server::mouse();
    s.attrs[2].2 = vec![0xC0; 5000];
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    let ev = h.take_events();
    assert!(matches!(ev.last(), Some(HogpEvent::Failed { reason, .. }) if reason.contains("4096")), "{ev:?}");

    // a map that does not read
    let mut s = Server::mouse();
    s.attrs[2].2 = vec![0x05, 0x01, 0x27];
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    assert!(h.failed());

    // no HID service at all
    let mut s = Server::mouse();
    s.attrs[0].2 = vec![0x0F, 0x18];
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    assert!(matches!(h.take_events().last(), Some(HogpEvent::Failed { reason, .. }) if reason.contains("no HID")));

    // services that never end: tiny groups, one per request, to 0xFFFF
    let mut h = Hogp::new(0);
    let mut steps = 0;
    while let Some(p) = h.pop_out() {
        steps += 1;
        let r = match p[0] {
            0x02 => vec![0x03, 23, 0],
            0x10 => {
                let s = u16::from_le_bytes([p[1], p[2]]);
                vec![0x11, 6, s as u8, (s >> 8) as u8, s as u8, (s >> 8) as u8, 0x12, 0x18]
            }
            _ => vec![0x01, p[0], 0, 0, 0x0A],
        };
        h.input(&r, 1);
        assert!(steps < 5000);
    }
    assert!(h.failed(), "discovery is bounded ({steps} requests)");

    // the kernel's request when the link closes: answered, not left to time out
    let mut s = Server::keyboard();
    let mut h = Hogp::new(0);
    converse(&mut h, &mut s, 1);
    h.take_events();
    assert!(h.get_report(0, 5, 1, uhid::INPUT_REPORT, 2));
    h.close();
    assert_eq!(h.take_events()[0], HogpEvent::Reply { svc: 0, id: 5, err: uhid::EIO, data: Some(vec![]) });
}

// ---- input devices through the core ----

struct Rig {
    d: Daemon,
    now: u64,
    store: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Rig {
        Rig::with_store(temp(name))
    }

    fn with_store(store: PathBuf) -> Rig {
        let opts = Options { store: Some(store.clone()), ..Options::quiet() };
        let mut d = Daemon::new(opts.clone(), 0);
        d.core = ready(opts, ON);
        d.hid.on_core(&Event::AdapterAdded(0), &d.core, 3);
        d.pump(3);
        Rig { d, now: 10, store }
    }

    fn feed(&mut self, p: &[u8]) {
        self.d.core.feed(p, self.now);
        self.d.pump(self.now);
    }

    fn io(&mut self) -> Vec<Io> {
        self.d.pump(self.now);
        std::iter::from_fn(|| self.d.hid.pop_io()).collect()
    }

    fn log(&mut self) -> Vec<String> {
        self.d.take_log()
    }

    /// The mgmt commands sent since last asked.
    fn mgmt(&mut self) -> Vec<Vec<u8>> {
        outs(&mut self.d.core)
    }

    fn at(&mut self, t: u64) {
        self.now = t;
        self.d.pump(t);
    }
}

fn connect_of(io: &[Io], kind: LinkKind) -> Option<hid::LinkId> {
    io.iter().find_map(|x| match x {
        Io::Connect { link, kind: k, .. } if *k == kind => Some(*link),
        _ => None,
    })
}

fn sent(io: &[Io], link: hid::LinkId) -> Vec<Vec<u8>> {
    io.iter()
        .filter_map(|x| match x {
            Io::Send { link: l, data } if *l == link => Some(data.clone()),
            _ => None,
        })
        .collect()
}

fn add_device(p: &[u8]) -> Option<(Address, u8, u8)> {
    (u16::from_le_bytes([p[0], p[1]]) == op::ADD_DEVICE).then(|| (Address::from_wire(&p[6..]), p[12], p[13]))
}

/// A classic keyboard found, paired and its link key kept (as stage 1's pairing leaves it).
fn pair_classic(r: &mut Rig, addr: [u8; 6]) {
    r.feed(&found(0, addr, 0, -50, 0, &[4, 0x0D, 0x40, 0x25, 0x00]));
    r.d.core.pair(0, Address(addr), r.now).unwrap();
    r.feed(&link_key_ev(1, addr));
    let mut p = addr.to_vec();
    p.push(0);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
}

/// SDP answered as the keyboard: its HID record, then its Device ID.
fn answer_sdp(r: &mut Rig, io: &[Io]) -> Vec<Io> {
    let sdp = connect_of(io, LinkKind::Sdp).expect("SDP asked first");
    r.d.hid.link_up(sdp, r.now);
    let io = r.io();
    let q = &sent(&io, sdp)[0];
    assert_eq!(q[0], sdp::pdu::SERVICE_SEARCH_ATTR_REQ);
    r.d.hid.link_data(sdp, &sdp_rsp(tid_of(q), &hid_lists(), &[]), r.now);
    let io = r.io();
    let q = &sent(&io, sdp)[0];
    assert_eq!(&q[5..10], &[0x35, 0x03, 0x19, 0x12, 0x00], "then the Device ID record");
    r.d.hid.link_data(sdp, &sdp_rsp(tid_of(q), &pnp_lists(), &[]), r.now);
    let io = r.io();
    assert!(io.contains(&Io::Close { link: sdp }));
    io
}

#[test]
fn a_classic_keyboard_works_after_pairing_by_sdp_and_hidp() {
    let mut r = Rig::new("hid-classic");
    pair_classic(&mut r, DEV);
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).any(|x| x == (dev(), 0, 1)), "it may connect again by itself");
    let io = r.io();
    let io = answer_sdp(&mut r, &io);
    let ctrl = connect_of(&io, LinkKind::Control).expect("then its control channel");
    assert!(matches!(&io[..], [.., Io::Connect { local, peer, peer_type: AddressType::BrEdr, .. }] if *local == Address(HCI0) && *peer == dev()));
    r.d.hid.link_up(ctrl, r.now);
    let intr = connect_of(&r.io(), LinkKind::Interrupt).expect("then its interrupt channel");
    r.d.hid.link_up(intr, r.now);
    let io = r.io();
    let Some(Io::HidpAdd { ctrl: c, intr: i, req }) = io.into_iter().find(|x| matches!(x, Io::HidpAdd { .. })) else { panic!("both given to HIDP") };
    assert_eq!((c, i), (ctrl, intr));
    assert_eq!(req.descriptor, RD);
    assert_eq!((req.vendor, req.product, req.version, req.country, req.subclass, req.parser), (0x046D, 0xB01A, 0x0100, 0x21, 0x80, 0x0111));
    assert_eq!(req.name, "Mouse");
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Connecting));
    r.d.hid.hidp_done(ctrl, Ok(()), r.now);
    r.d.pump(r.now);
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Ready));
    assert!(r.log().iter().any(|l| l == "event input-ready hci0 00:1A:7D:DA:71:13"));
    // the record kept beside its keys
    let file = r.store.join(Address(HCI0).file_name()).join(format!("{}.hid", dev().file_name()));
    let c = HidCache::from_text(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(c.record.as_ref().map(|x| x.descriptor.clone()), Some(RD.to_vec()));
    assert_eq!(c.pnp.map(|p| p.vendor), Some(0x046D));
    assert_eq!(c.transport, AddressType::BrEdr);
    // the stage-1 store still sees only the device's keys
    assert_eq!(Store::new(&r.store).load(Address(HCI0)).len(), 1);
}

#[test]
fn after_a_restart_a_keyboard_that_reconnects_is_taken_without_sdp() {
    let mut r = Rig::new("hid-restart");
    pair_classic(&mut r, DEV);
    let io = r.io();
    answer_sdp(&mut r, &io);
    let store = r.store.clone();
    // the machine restarts: a new owner on the same store
    let mut r = Rig::with_store(store);
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).any(|x| x == (dev(), 0, 1)), "given to the kernel again at start");
    let io = r.io();
    let ours = connect_of(&io, LinkKind::Control).expect("one page at start, straight to HID's channels");
    assert!(connect_of(&io, LinkKind::Sdp).is_none());
    // the device opens its channels first
    let c = r.d.hid.accepted(Address(HCI0), dev(), hidp::PSM_CONTROL, r.now).expect("its control channel taken");
    assert!(r.io().contains(&Io::Close { link: ours }), "this side's attempt given up");
    let i = r.d.hid.accepted(Address(HCI0), dev(), hidp::PSM_INTERRUPT, r.now).expect("its interrupt channel taken");
    assert!(r.io().iter().any(|x| matches!(x, Io::HidpAdd { ctrl, intr, .. } if *ctrl == c && *intr == i)));
    // a stranger, a wrong adapter, and an interrupt channel without a control one are refused
    assert_eq!(r.d.hid.accepted(Address(HCI0), Address([9; 6]), hidp::PSM_CONTROL, r.now), None);
    assert_eq!(r.d.hid.accepted(Address(HCI1), dev(), hidp::PSM_CONTROL, r.now), None);
    assert_eq!(r.d.hid.accepted(Address(HCI0), dev(), hidp::PSM_INTERRUPT, r.now), None);
}

#[test]
fn a_device_off_is_paged_ever_more_slowly_and_one_that_reconnects_itself_never() {
    assert_eq!((1..=10).map(backoff).collect::<Vec<_>>(), [2000, 4000, 8000, 16000, 32000, 64000, 128000, 256000, 300000, 300000]);
    let mut r = Rig::new("hid-backoff");
    pair_classic(&mut r, DEV);
    let io = r.io();
    let io = answer_sdp(&mut r, &io);
    // its record says the host reconnects it: page after page, waiting longer each time
    let mut link = connect_of(&io, LinkKind::Control).unwrap();
    let mut t = r.now;
    for n in 1..=4u32 {
        r.d.hid.link_closed(link, "Host is down", t);
        assert!(r.io().is_empty(), "no new page before the wait");
        t += backoff(n);
        r.at(t - 1);
        assert!(connect_of(&r.io(), LinkKind::Control).is_none());
        r.at(t);
        link = connect_of(&r.io(), LinkKind::Control).unwrap_or_else(|| panic!("paged again after {} ms", backoff(n)));
        assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Connecting));
    }

    // a keyboard whose record says it reconnects by itself: one page, then waiting for it
    let store = temp("hid-self");
    let mut c = HidCache::new(AddressType::BrEdr);
    c.record = Some(sdp::HidRecord { descriptor: RD.to_vec(), parser: 0x0111, reconnect_initiate: true, ..Default::default() });
    seed(&store, DEV, &c);
    let mut r = Rig::with_store(store);
    let link = connect_of(&r.io(), LinkKind::Control).unwrap();
    r.d.hid.link_closed(link, "Host is down", r.now);
    for t in [r.now + 1000, r.now + 400_000] {
        r.at(t);
        assert!(r.io().is_empty(), "not paged again");
    }
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Off));
}

/// A paired classic device put in a store as a restart finds it: keys and its `.hid` file.
fn seed(store: &std::path::Path, addr: [u8; 6], c: &HidCache) {
    let st = Store::new(store);
    let mut rec = Record::new(Address(addr));
    rec.class = Some(0x002540);
    rec.link_key = Some(LinkKey { address: Address(addr), address_type: AddressType::BrEdr, key_type: 5, value: [0xAA; 16], pin_len: 0 });
    st.save(Address(HCI0), &rec).unwrap();
    std::fs::write(st.adapter_dir(Address(HCI0)).join(format!("{}.hid", Address(addr).file_name())), c.to_text()).unwrap();
}

fn self_reconnecting(name: &str, addrs: &[[u8; 6]]) -> Rig {
    let store = temp(name);
    let mut c = HidCache::new(AddressType::BrEdr);
    c.record = Some(sdp::HidRecord { descriptor: RD.to_vec(), parser: 0x0111, reconnect_initiate: true, ..Default::default() });
    for a in addrs {
        seed(&store, *a, &c);
    }
    let mut r = Rig::with_store(store);
    for x in r.io() {
        if let Io::Connect { link, .. } = x {
            r.d.hid.link_closed(link, "Host is down", r.now);
        }
    }
    r.io();
    r
}

fn incoming(r: &mut Rig, addr: [u8; 6]) -> Option<(hid::LinkId, hid::LinkId)> {
    let c = r.d.hid.accepted(Address(HCI0), Address(addr), hidp::PSM_CONTROL, r.now)?;
    let i = r.d.hid.accepted(Address(HCI0), Address(addr), hidp::PSM_INTERRUPT, r.now)?;
    r.io();
    r.d.hid.hidp_done(c, Ok(()), r.now);
    r.d.pump(r.now);
    Some((c, i))
}

#[test]
fn a_device_that_drops_over_and_over_is_refused_for_a_while() {
    let mut r = self_reconnecting("hid-storm", &[DEV]);
    for n in 1..=hid::INCOMING_PAUSE_AFTER {
        let (c, _) = incoming(&mut r, DEV).unwrap_or_else(|| panic!("session {n} taken"));
        assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Ready));
        r.now += 1000;
        r.d.hid.link_closed(c, "the channel closed", r.now);
        r.io();
    }
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Waiting));
    assert!(r.d.hid.accepted(Address(HCI0), dev(), hidp::PSM_CONTROL, r.now).is_none(), "refused while it waits");
    r.now += backoff(hid::INCOMING_PAUSE_AFTER);
    r.d.pump(r.now);
    assert!(incoming(&mut r, DEV).is_some(), "taken again after the wait");
    // a long session clears the count
    r.now += hid::STABLE_SESSION;
    let (c, _) = incoming(&mut r, DEV).unwrap();
    r.now += hid::STABLE_SESSION;
    r.d.hid.link_closed(c, "the channel closed", r.now);
    r.io();
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Off));
}

#[test]
fn two_keyboards_each_their_own() {
    const DEV2: [u8; 6] = [0x22, 0x22, 0x22, 0x22, 0x1A, 0x00];
    let mut r = self_reconnecting("hid-two", &[DEV, DEV2]);
    assert_eq!(r.d.hid.devices().len(), 2);
    let (c1, _) = incoming(&mut r, DEV).unwrap();
    let (c2, _) = incoming(&mut r, DEV2).unwrap();
    assert_ne!(c1, c2);
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Ready));
    assert_eq!(r.d.hid.state(0, Address(DEV2)), Some(InputState::Ready));
    r.d.hid.link_closed(c1, "the channel closed", r.now);
    assert_eq!(r.d.hid.state(0, Address(DEV2)), Some(InputState::Ready), "one going leaves the other");
}

#[test]
fn a_report_descriptor_that_does_not_read_is_not_given_to_the_kernel() {
    let mut r = Rig::new("hid-bad-rd");
    pair_classic(&mut r, DEV);
    let io = r.io();
    let sdp_link = connect_of(&io, LinkKind::Sdp).unwrap();
    r.d.hid.link_up(sdp_link, r.now);
    let q = sent(&r.io(), sdp_link)[0].clone();
    let mut lists = hid_lists();
    // the descriptor's last item now asks for 4 bytes it does not have
    let i = lists.iter().position(|&b| b == 0xC0).unwrap();
    lists[i] = 0xC3;
    r.d.hid.link_data(sdp_link, &sdp_rsp(tid_of(&q), &lists, &[]), r.now);
    let q = sent(&r.io(), sdp_link)[0].clone();
    r.d.hid.link_data(sdp_link, &sdp_rsp(tid_of(&q), &pnp_lists(), &[]), r.now);
    let ctrl = connect_of(&r.io(), LinkKind::Control).unwrap();
    r.d.hid.link_up(ctrl, r.now);
    let intr = connect_of(&r.io(), LinkKind::Interrupt).unwrap();
    r.d.hid.link_up(intr, r.now);
    let io = r.io();
    assert!(!io.iter().any(|x| matches!(x, Io::HidpAdd { .. })));
    assert!(io.contains(&Io::Close { link: ctrl }) && io.contains(&Io::Close { link: intr }));
    assert!(r.log().iter().any(|l| l.contains("input-failed") && l.contains("does not read")));
}

/// An LE device found by its advertising, connected and paired (its LTK kept).
fn pair_le(r: &mut Rig, addr: [u8; 6], appearance: u16) {
    r.feed(&found(0, addr, 1, -40, 0, &[3, 0x19, appearance as u8, (appearance >> 8) as u8]));
    r.d.core.pair(0, Address(addr), r.now).unwrap();
    r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, addr, 1, &[0, 0, 0, 0, 0, 0]));
    let mut ltk = vec![1];
    ltk.extend_from_slice(&addr);
    ltk.extend_from_slice(&[1, 0x02, 0x00, 16, 0, 0]);
    ltk.extend_from_slice(&[0; 8]);
    ltk.extend_from_slice(&[0x55; 16]);
    r.feed(&packet(ev::NEW_LONG_TERM_KEY, 0, &ltk));
    let mut p = addr.to_vec();
    p.push(1);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
}

/// GATT answered by `s` until the rig sends nothing more; the I/O besides the ATT traffic.
fn serve_att(r: &mut Rig, s: &mut Server, att_link: hid::LinkId) -> Vec<Io> {
    let mut rest = vec![];
    for _ in 0..10_000 {
        let io = r.io();
        if io.is_empty() {
            return rest;
        }
        for x in io {
            match x {
                Io::Send { link, data } if link == att_link => {
                    if let Some(a) = s.answer(&data) {
                        r.d.hid.link_data(att_link, &a, r.now);
                    }
                }
                other => rest.push(other),
            }
        }
    }
    panic!("GATT does not end");
}

const LE: [u8; 6] = [0x01, 0x00, 0x00, 0xEF, 0xBE, 0x0C];

fn le_ready(r: &mut Rig, s: &mut Server) -> (hid::LinkId, hid::UhidId) {
    let att = connect_of(&r.io(), LinkKind::Att).expect("ATT opened on the kernel's connection");
    r.d.hid.link_up(att, r.now);
    let io = serve_att(r, s, att);
    let uh = io.iter().find_map(|x| if let Io::UhidCreate { uhid, .. } = x { Some(*uhid) } else { None }).expect("a uhid device");
    (att, uh)
}

/// Paired while its link was already up: it was never found by a scan, so no class of it is known.
#[test]
fn a_classic_device_of_no_known_class_is_asked_whether_it_types() {
    let pair_unseen = |r: &mut Rig| {
        r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, DEV, 0, &[0, 0, 0, 0, 0, 0]));
        r.d.core.pair(0, dev(), r.now).unwrap();
        r.feed(&link_key_ev(1, DEV));
        let mut p = DEV.to_vec();
        p.push(0);
        r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
    };
    let mut r = Rig::new("hid-unseen");
    pair_unseen(&mut r);
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).next().is_none(), "not taken for an input device yet");
    let io = r.io();
    let io = answer_sdp(&mut r, &io);
    assert!(connect_of(&io, LinkKind::Control).is_some(), "a keyboard after all");
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).any(|x| x == (dev(), 0, 1)));

    // headphones: asked once, let go of, and no failure told
    let mut r = Rig::new("hid-unseen-2");
    pair_unseen(&mut r);
    let sdp = connect_of(&r.io(), LinkKind::Sdp).expect("asked");
    r.log();
    r.d.hid.link_up(sdp, r.now);
    let q = sent(&r.io(), sdp);
    let tid = u16::from_be_bytes([q[0][1], q[0][2]]);
    r.d.hid.link_data(sdp, &sdp_rsp(tid, &[0x35, 0], &[]), r.now);
    assert!(r.io().iter().any(|x| matches!(x, Io::Close { link } if *link == sdp)));
    assert!(!r.log().iter().any(|l| l.contains("input-failed")));
    r.at(r.now + 600_000);
    assert!(!r.io().iter().any(|x| matches!(x, Io::Connect { .. })), "never asked again");
}

#[test]
fn an_le_mouse_works_after_pairing_by_hid_over_gatt_and_uhid() {
    let mut r = Rig::new("hid-le");
    pair_le(&mut r, LE, 0x03C2);
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).any(|x| x == (Address(LE), 1, 2)), "the kernel connects to it when it is seen");
    let att = connect_of(&r.io(), LinkKind::Att).unwrap();
    r.d.hid.link_up(att, r.now);
    let mut s = Server::mouse();
    let io = serve_att(&mut r, &mut s, att);
    let Some(Io::UhidCreate { event, .. }) = io.iter().find(|x| matches!(x, Io::UhidCreate { .. })) else { panic!() };
    assert_eq!(&event[280..], &mouse_map()[..], "the Report Map is the device's descriptor");
    assert_eq!(&event[196..213], b"0c:be:ef:00:00:01");
    assert_eq!(r.d.hid.state(0, Address(LE)), Some(InputState::Ready));
    let uh = io.iter().find_map(|x| if let Io::UhidCreate { uhid, .. } = x { Some(*uhid) } else { None }).unwrap();
    // a movement
    r.d.hid.link_data(att, &[0x1B, 0x05, 0x00, 1, 5, 0xFB], r.now);
    assert_eq!(r.io(), [Io::UhidWrite { uhid: uh, event: uhid::input2(&[1, 5, 0xFB]) }]);
    // it goes away with its button held: let go, the device kept a while
    r.now += 60_000;
    r.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[1]));
    let io = r.io();
    assert!(io.contains(&Io::UhidWrite { uhid: uh, event: uhid::input2(&[0, 0, 0]) }), "{io:?}");
    assert!(io.contains(&Io::Close { link: att }));
    assert!(!io.iter().any(|x| matches!(x, Io::UhidDestroy { .. })));
    // back within the while: the same device taken back, no new one
    r.now += 5_000;
    r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, LE, 1, &[0, 0, 0, 0, 0, 0]));
    let att2 = connect_of(&r.io(), LinkKind::Att).unwrap();
    r.d.hid.link_up(att2, r.now);
    let mut s = Server::mouse();
    let io = serve_att(&mut r, &mut s, att2);
    assert!(!io.iter().any(|x| matches!(x, Io::UhidCreate { .. } | Io::UhidDestroy { .. })), "{io:?}");
    r.d.hid.link_data(att2, &[0x1B, 0x05, 0x00, 0, 1, 1], r.now);
    assert_eq!(r.io(), [Io::UhidWrite { uhid: uh, event: uhid::input2(&[0, 1, 1]) }]);
    // gone for longer: destroyed after the while
    r.now += 60_000;
    r.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[1]));
    r.io();
    r.at(r.now + hid::UHID_LINGER);
    assert!(r.io().contains(&Io::UhidDestroy { uhid: uh }));
}

#[test]
fn an_le_keyboard_lights_and_reports_through_uhid() {
    let mut r = Rig::new("hid-le-kbd");
    pair_le(&mut r, LE, 0x03C1);
    let mut s = Server::keyboard();
    let (att, uh) = le_ready(&mut r, &mut s);
    assert!(r.log().iter().any(|l| l == "event battery hci0 0C:BE:EF:00:00:01 87"));
    assert_eq!(r.d.hid.battery(0, Address(LE)), Some(87));
    // UHID_START: the kernel numbers output reports; then caps lock's light
    let mut start = vec![2, 0, 0, 0];
    start.extend_from_slice(&uhid::NUMBERED_OUTPUT.to_ne_bytes());
    r.d.hid.uhid_event(uh, &start, r.now);
    let mut out = vec![0u8; uhid::EVENT_LEN];
    out[..4].copy_from_slice(&6u32.to_ne_bytes());
    out[4] = 1;
    out[5] = 0x02;
    out[4100..4102].copy_from_slice(&2u16.to_ne_bytes());
    out[4102] = uhid::OUTPUT_REPORT;
    r.d.hid.uhid_event(uh, &out, r.now);
    assert_eq!(r.io(), [Io::Send { link: att, data: vec![0x52, 0x12, 0x00, 0x02] }]);
    // GET_REPORT of a report it does not have: refused at once
    let mut gr = vec![];
    gr.extend_from_slice(&9u32.to_ne_bytes());
    gr.extend_from_slice(&33u32.to_ne_bytes());
    gr.extend_from_slice(&[7, uhid::FEATURE_REPORT]);
    r.d.hid.uhid_event(uh, &gr, r.now);
    assert_eq!(r.io(), [Io::UhidWrite { uhid: uh, event: uhid::get_report_reply(33, uhid::EIO, &[]) }]);
    // one it has: read from the device, answered with its ID first
    gr[8] = 1;
    gr[9] = uhid::INPUT_REPORT;
    r.d.hid.uhid_event(uh, &gr, r.now);
    let rest = serve_att(&mut r, &mut s, att);
    assert_eq!(rest, [Io::UhidWrite { uhid: uh, event: uhid::get_report_reply(33, 0, &[1, 0, 0, 0, 0, 0, 0, 0, 0]) }]);
    // a key held when the link drops is let go
    r.d.hid.link_data(att, &[0x1B, 0x0E, 0x00, 0, 0, 4, 0, 0, 0, 0, 0], r.now);
    r.io();
    r.d.hid.link_closed(att, "the channel closed", r.now);
    let io = r.io();
    assert!(io.contains(&Io::UhidWrite { uhid: uh, event: uhid::input2(&[1, 0, 0, 0, 0, 0, 0, 0, 0]) }), "{io:?}");
    // while it is away the kernel's questions are answered at once
    r.d.hid.uhid_event(uh, &gr, r.now);
    assert_eq!(r.io(), [Io::UhidWrite { uhid: uh, event: uhid::get_report_reply(33, uhid::EIO, &[]) }]);
}

#[test]
fn an_le_device_failing_over_and_over_loses_its_auto_connection_for_a_while() {
    let mut r = Rig::new("hid-le-storm");
    pair_le(&mut r, LE, 0x03C2);
    r.mgmt();
    for n in 1..=hid::LE_PAUSE_AFTER {
        if n > 1 {
            r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, LE, 1, &[0, 0, 0, 0, 0, 0]));
        }
        let att = connect_of(&r.io(), LinkKind::Att).unwrap_or_else(|| panic!("attempt {n}"));
        r.d.hid.link_up(att, r.now);
        r.io();
        // the device drops in the middle of discovery
        r.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[3]));
        r.io();
        r.now += 100;
    }
    let removed = r.mgmt().iter().any(|p| u16::from_le_bytes([p[0], p[1]]) == op::REMOVE_DEVICE);
    assert!(removed, "the kernel stops connecting to it");
    assert_eq!(r.d.hid.state(0, Address(LE)), Some(InputState::Waiting));
    // a connection in the wait (another program's) is left alone
    r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, LE, 1, &[0, 0, 0, 0, 0, 0]));
    assert!(connect_of(&r.io(), LinkKind::Att).is_none());
    r.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[3]));
    r.at(r.now + backoff(hid::LE_PAUSE_AFTER));
    assert!(r.mgmt().iter().filter_map(|p| add_device(p)).any(|x| x == (Address(LE), 1, 2)), "given back after the wait");
}

#[test]
fn a_device_that_forgot_its_pairing_is_said_and_not_retried() {
    let mut r = Rig::new("hid-lost");
    pair_le(&mut r, LE, 0x03C2);
    let mut s = Server::mouse();
    le_ready(&mut r, &mut s);
    r.log();
    // the link ends for an authentication failure: the device has no key for this computer
    r.mgmt();
    r.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[4]));
    assert!(r.log().iter().any(|l| l == "event pairing-lost hci0 0C:BE:EF:00:00:01"));
    assert_eq!(r.d.hid.state(0, Address(LE)), Some(InputState::Lost));
    // and the kernel stops connecting it whenever it advertises (it did, every second, on the VM)
    let removes = r.mgmt().iter().filter(|p| u16::from_le_bytes([p[0], p[1]]) == op::REMOVE_DEVICE).count();
    assert_eq!(removes, 1, "an LE device that forgot its pairing leaves the kernel's auto-connection list once");
    r.now += 3_600_000;
    r.d.pump(r.now);
    assert!(!r.mgmt().iter().any(|p| u16::from_le_bytes([p[0], p[1]]) == op::ADD_DEVICE), "nor comes back to it by itself");
    r.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, LE, 1, &[0, 0, 0, 0, 0, 0]));
    assert!(connect_of(&r.io(), LinkKind::Att).is_none());
    assert!(r.d.hid.connect(0, Address(LE), &r.d.core, r.now).is_err());
    let core = &r.d.core;
    assert!(core.device(0, Address(LE)).is_some_and(|d| d.paired), "its keys are not deleted on a guess");
}

#[test]
fn forgetting_an_input_device_ends_it_everywhere() {
    let mut r = Rig::new("hid-forget");
    pair_le(&mut r, LE, 0x03C2);
    let mut s = Server::mouse();
    let (att, uh) = le_ready(&mut r, &mut s);
    let file = r.store.join(Address(HCI0).file_name()).join(format!("{}.hid", Address(LE).file_name()));
    assert!(file.exists());
    r.mgmt();
    r.d.core.forget(0, Address(LE), r.now).unwrap();
    r.d.pump(r.now);
    let io = r.io();
    assert!(io.contains(&Io::Close { link: att }) && io.contains(&Io::UhidDestroy { uhid: uh }), "{io:?}");
    assert!(r.mgmt().iter().any(|p| u16::from_le_bytes([p[0], p[1]]) == op::REMOVE_DEVICE));
    assert!(!file.exists());
    assert!(r.d.hid.state(0, Address(LE)).is_none());
}

#[test]
fn an_adapter_unplugged_mid_connection_takes_its_devices_with_it() {
    let mut r = Rig::new("hid-unplug");
    pair_le(&mut r, LE, 0x03C2);
    let mut s = Server::mouse();
    let (att, uh) = le_ready(&mut r, &mut s);
    r.feed(&packet(ev::INDEX_REMOVED, 0, &[]));
    let io = r.io();
    assert!(io.contains(&Io::Close { link: att }) && io.contains(&Io::UhidDestroy { uhid: uh }));
    assert!(r.d.hid.devices().is_empty());
    assert_eq!(r.d.hid.link_count(), 0);
    // late news of the closed channel and the destroyed device is nothing
    r.d.hid.link_data(att, &[0x1B, 0x05, 0x00, 1, 2, 3], r.now);
    r.d.hid.uhid_event(uh, &[4, 0, 0, 0], r.now);
    assert!(r.io().is_empty());
}

#[test]
fn turning_bluetooth_off_closes_inputs_and_on_pages_them_once() {
    let mut r = self_reconnecting("hid-power", &[DEV]);
    let (c, i) = incoming(&mut r, DEV).unwrap();
    r.feed(&packet(ev::NEW_SETTINGS, 0, &OFF.to_le_bytes()));
    let io = r.io();
    assert!(io.contains(&Io::Close { link: c }) && io.contains(&Io::Close { link: i }));
    assert_eq!(r.d.hid.state(0, dev()), Some(InputState::Off));
    r.feed(&packet(ev::NEW_SETTINGS, 0, &ON.to_le_bytes()));
    assert!(connect_of(&r.io(), LinkKind::Control).is_some(), "paged once when it comes on");
}

#[test]
fn the_input_record_file_reads_back_and_bad_parts_are_dropped() {
    let mut c = HidCache::new(AddressType::BrEdr);
    c.name = Some("แป้นพิมพ์\nปลอม".into());
    c.record = Some(sdp::HidRecord { descriptor: RD.to_vec(), parser: 0x0111, subclass: 0x40, country: 33, virtual_cable: true, reconnect_initiate: false, normally_connectable: true, boot_device: true, name: Some("K".into()) });
    c.pnp = Some(sdp::Pnp { source: 1, vendor: 2, product: 3, version: 4 });
    let t = c.to_text();
    assert_eq!(t.lines().filter(|l| l.starts_with("name")).count(), 1, "a name is one line");
    let back = HidCache::from_text(&t).unwrap();
    assert_eq!(back.record, c.record);
    assert_eq!(back.pnp, c.pnp);
    assert_eq!(back.name.as_deref(), Some("แป้นพิมพ์ปลอม"));
    let broken = t.replace(&format!("descriptor = {}", RD.iter().map(|b| format!("{b:02x}")).collect::<String>()), "descriptor = 05zz");
    assert!(HidCache::from_text(&broken).unwrap().record.is_none(), "SDP is asked again");
    let huge = format!("transport = bredr\ndescriptor = {}\n", "c0".repeat(5000));
    assert!(HidCache::from_text(&huge).unwrap().record.is_none());
    assert!(HidCache::from_text("name = x\n").is_none(), "no transport, no record");
}

// ---- the control socket ----

#[test]
fn control_requests_parsed_and_refused_plainly() {
    assert_eq!(control::parse("list"), Ok(Req::List));
    assert_eq!(control::parse("devices hci1\r"), Ok(Req::Devices(Some(1))));
    assert_eq!(control::parse("scan on"), Ok(Req::Scan(true, None)));
    assert_eq!(control::parse("pair 00:1A:7D:DA:71:13 hci0 le-random"), Ok(Req::Pair(dev(), Some(0), Some(AddressType::LeRandom))));
    assert_eq!(control::parse("confirm 00:1a:7d:da:71:13 no"), Ok(Req::Confirm(dev(), false)));
    assert_eq!(control::parse("passkey 00:1A:7D:DA:71:13 012345"), Ok(Req::Passkey(dev(), Some(12345))));
    assert_eq!(control::parse("pin 00:1A:7D:DA:71:13 no"), Ok(Req::Pin(dev(), None)));
    assert_eq!(control::parse("  watch   on "), Ok(Req::Watch(true)));
    for (line, code) in [
        ("", "usage"),
        ("scan maybe", "usage"),
        ("pair zz", "invalid"),
        ("pair 00:1A:7D:DA:71:13 usb", "usage"),
        ("passkey 00:1A:7D:DA:71:13 1234567", "invalid"),
        ("pin 00:1A:7D:DA:71:13 12345678901234567", "invalid"),
        ("list\u{7}", "invalid"),
        ("devices hciX", "invalid"),
        ("a b c d e f g h i", "usage"),
        ("rm -rf /", "usage"),
    ] {
        assert!(matches!(control::parse(line), Err(Refused(c, _)) if c == code), "{line:?}");
    }
    assert_eq!(control::quote("a\"b\\c\nd"), "\"a\\\"b\\\\cd\"");
}

#[test]
fn a_client_s_lines_come_whole_and_bounded() {
    let mut c = Client::new();
    assert!(c.feed(b"li").is_empty());
    assert_eq!(c.feed(b"st\ndev"), [Ok("list".to_string())]);
    assert_eq!(c.feed(b"ices\n"), [Ok("devices".to_string())]);
    let mut long = vec![b'x'; 5000];
    long.extend_from_slice(b"\nlist\n");
    let l = c.feed(&long);
    assert!(matches!(&l[0], Err(Refused("line-too-long", _))));
    assert_eq!(l[1], Ok("list".to_string()), "the next line reads");
    assert!(matches!(&c.feed(b"\xff\xfe\n")[0], Err(Refused("not-utf8", _))));
    assert_eq!(c.feed(&vec![b'y'; 1_000_000]).len(), 0, "a line that never ends holds no more than MAX_LINE");
}

#[test]
fn a_client_that_never_reads_costs_a_bounded_buffer() {
    let mut c = Client::new();
    c.watch = true;
    for i in 0..100_000 {
        c.event(&format!("event device-changed hci0 00:00:00:00:{:02X}:{:02X}", i / 256 % 256, i % 256));
    }
    assert!(c.waiting() <= control::MAX_OUT - control::ANSWER_ROOM);
    assert!(c.dropped > 0);
    c.answer(&["ok".into()]);
    assert!(!c.closing, "room kept for answers");
    while !c.pending().is_empty() {
        let n = c.pending().len();
        c.consume(n);
    }
    c.event("event scanning hci0 off");
    let text = String::from_utf8(c.pending().to_vec()).unwrap();
    assert!(text.starts_with("event overflow "), "{text}");
    assert!(text.ends_with("event scanning hci0 off\n"));
    // answers that would not fit: the client is let go
    let mut c = Client::new();
    let big = vec!["x".repeat(1000); 300];
    c.answer(&big);
    assert!(c.closing && c.done());
    // a client that does not watch gets no events
    let mut c = Client::new();
    c.event("event x");
    assert_eq!(c.waiting(), 0);
}

fn read_all(d: &mut Daemon, id: u32) -> String {
    let c = d.client(id).unwrap();
    let mut v = vec![];
    while !c.pending().is_empty() {
        let n = c.pending().len();
        v.extend_from_slice(c.pending());
        c.consume(n);
    }
    String::from_utf8(v).unwrap()
}

#[test]
fn the_control_socket_answers_and_shares_the_scan() {
    let mut r = Rig::new("ctl");
    let a = r.d.client_open().unwrap();
    let b = r.d.client_open().unwrap();
    r.d.client_input(a, b"list\n", 20);
    assert_eq!(read_all(&mut r.d, a), "adapter hci0 06:05:04:03:02:01 power=on scan=off visible=off connectable=on rfkill=no version=5.0 \"phai\"\nok\n");
    r.d.client_input(a, b"watch on\nscan on\n", 20);
    r.d.client_input(b, b"scan on\n", 20);
    assert!(opcodes(&r.mgmt()).contains(&op::START_DISCOVERY));
    r.feed(&cc(0, op::START_DISCOVERY, 0, &[0x07]));
    r.feed(&found(0, DEV, 0, -50, 0, &[4, 0x0D, 0x40, 0x25, 0x00]));
    let text = read_all(&mut r.d, a);
    assert!(text.contains("event scanning hci0 on\n") && text.contains("event device-found hci0 00:1A:7D:DA:71:13\n"), "{text}");
    assert_eq!(read_all(&mut r.d, b), "ok\n", "b does not watch");
    r.d.client_input(b, b"devices\n", 20);
    assert_eq!(
        read_all(&mut r.d, b),
        "device hci0 00:1A:7D:DA:71:13 bredr keyboard paired=no saved=no connected=no input=- battery=- rssi=-50 \"Keyboard (00:1A:7D:DA:71:13)\"\nok\n"
    );
    // a says off; b still looks: the scan goes on. b goes away: it stops
    r.d.client_input(a, b"scan off\n", 21);
    assert!(!opcodes(&r.mgmt()).contains(&op::STOP_DISCOVERY));
    r.d.client_close(b, 22);
    assert!(opcodes(&r.mgmt()).contains(&op::STOP_DISCOVERY));
    // questions not asked, adapters that are not there, words that are not requests
    r.d.client_input(a, b"confirm 00:1A:7D:DA:71:13 yes\npower on hci7\nhello\n", 23);
    let text = read_all(&mut r.d, a);
    let errs: Vec<&str> = text.lines().filter(|l| l.starts_with("error ")).map(|l| l.split(' ').nth(1).unwrap()).collect();
    assert_eq!(errs, ["not-asked", "no-adapter", "usage"], "{text}");
    r.d.client_input(a, b"quit\n", 24);
    assert_eq!(read_all(&mut r.d, a), "ok\n");
    assert!(r.d.client(a).unwrap().done());
}

#[test]
fn pairing_questions_go_to_watchers_and_their_answers_come_back() {
    let mut r = Rig::new("ctl-pair");
    let a = r.d.client_open().unwrap();
    r.d.client_input(a, b"watch on\n", 20);
    r.feed(&found(0, DEV, 0, -50, 0, &[]));
    r.d.client_input(a, b"pair 00:1A:7D:DA:71:13\n", 21);
    assert!(opcodes(&r.mgmt()).contains(&op::PAIR_DEVICE));
    r.feed(&addr_ev(ev::USER_CONFIRM_REQUEST, 0, DEV, 0, &[0, 0x40, 0xE2, 0x01, 0x00]));
    let text = read_all(&mut r.d, a);
    assert!(text.contains("event request hci0 00:1A:7D:DA:71:13 confirm 123456\n"), "{text}");
    r.d.client_input(a, b"confirm 00:1A:7D:DA:71:13 yes\n", 22);
    assert!(read_all(&mut r.d, a).ends_with("ok\n"));
    assert!(opcodes(&r.mgmt()).contains(&op::USER_CONFIRM_REPLY));
}

#[test]
fn clients_are_bounded_and_garbage_is_only_refused() {
    let mut r = Rig::new("ctl-many");
    let ids: Vec<u32> = (0..control::MAX_CLIENTS).map(|_| r.d.client_open().unwrap()).collect();
    assert!(r.d.client_open().is_none());
    r.d.client_close(ids[0], 20);
    assert!(r.d.client_open().is_some());
    // bytes of every kind, as a broken or hostile client sends them
    let mut x: u32 = 12345;
    let mut junk = vec![];
    for _ in 0..200_000 {
        x = x.wrapping_mul(1103515245).wrapping_add(12345);
        junk.push((x >> 16) as u8);
    }
    r.d.client_input(ids[1], &junk, 21);
    let c = r.d.client(ids[1]).unwrap();
    assert!(c.waiting() <= control::MAX_OUT);
    let text = read_all(&mut r.d, ids[1]);
    assert!(text.lines().all(|l| l.starts_with("error ") || l == "ok" || l.starts_with("adapter ") || l.starts_with("device ") || l.starts_with("help ")), "only answers");
}

#[test]
fn input_events_reach_watchers_with_their_words() {
    assert_eq!(control::hid_event_line(&hid::HidEvent::Failed(0, dev(), "it said \"no\"".into())), "event input-failed hci0 00:1A:7D:DA:71:13 \"it said \\\"no\\\"\"");
    assert_eq!(control::event_line(&Event::Disconnected(1, dev(), mgmt::Reason(3))), "event disconnected hci1 00:1A:7D:DA:71:13 3");
    assert_eq!(control::event_line(&Event::Failed(0xffff, Action::Setup, Status::BUSY)), "event failed - setup 0x0a");
    assert_eq!(
        control::event_line(&Event::Request(0, Request::ShowPasskey { address: dev(), passkey: 42, entered: 3 })),
        "event request hci0 00:1A:7D:DA:71:13 show-passkey 000042 3"
    );
    assert_eq!(InputState::Lost.word(), "lost");
}

#[test]
fn a_hid_name_of_control_characters_is_no_name() {
    // phai-fuzz bt-text, 2026-12-11: read as Some(""), written back as none, read again as None
    let b = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fuzz/hid-name-only-control.hid")).unwrap();
    let s = String::from_utf8_lossy(&b);
    if let Some(h) = HidCache::from_text(&s) {
        assert_eq!(h.name, None);
        assert_eq!(HidCache::from_text(&h.to_text()), Some(h), "written and read again, the same");
    }
}

// ---- a speaker, through the whole service ----

#[test]
fn a_speaker_found_twice_is_listed_once_and_connected_when_paired() {
    use crate::audio::Io as SoundIo;
    let mut r = Rig::new("speaker");
    r.d.audio.on_core(&Event::AdapterAdded(0), &r.d.core, 3);
    let name = [7, 9, b'J', b'B', b'L', b' ', b'G', b'o'];
    // its Low Energy face at an address of its own, then the classic one: Class of Device 0x240414, a loudspeaker
    let low = [9, 8, 7, 6, 5, 0xC4];
    r.feed(&found(0, low, 2, -50, 0, &name));
    let id = r.d.client_open().unwrap();
    let list = |r: &mut Rig| r.d.request(id, "devices", r.now).into_iter().filter(|l| l.starts_with("device ")).collect::<Vec<_>>();
    assert_eq!(list(&mut r).len(), 1);
    let mut eir = vec![4, 0x0d, 0x14, 0x04, 0x24];
    eir.extend_from_slice(&name);
    r.feed(&found(0, DEV, 0, -50, 0, &eir));
    let l = list(&mut r);
    assert!(l.len() == 1 && l[0].contains(" bredr speaker "), "{l:?}");
    // paired: a moment for it to begin by itself, then called
    r.d.core.pair(0, dev(), r.now).unwrap();
    r.feed(&link_key_ev(1, DEV));
    let mut p = DEV.to_vec();
    p.push(0);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
    r.at(20);
    assert!(r.d.audio.pop_io().is_none());
    r.at(20 + 2 * crate::audio::LET_IT_BEGIN);
    assert!(matches!(r.d.audio.pop_io(), Some(SoundIo::Connect { peer, .. }) if peer.0 == DEV));
    assert!(list(&mut r)[0].contains("input=connecting"));
}

/// The kernel's word that `random` said `public` is its own, with no key.
fn also_ev(random: [u8; 6], public: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0];
    p.extend_from_slice(&random);
    p.extend_from_slice(&public);
    p.push(1);
    p.extend_from_slice(&[0; 16]);
    packet(ev::NEW_IRK, 0, &p)
}

#[test]
fn a_speaker_paired_by_low_energy_is_paired_again_where_its_sound_is() {
    use crate::audio::Io as SoundIo;
    let mut r = Rig::new("speaker-low");
    r.d.audio.on_core(&Event::AdapterAdded(0), &r.d.core, 3);
    let low = [9, 8, 7, 6, 5, 0x55];
    r.feed(&found(0, low, 2, -50, 0, &[7, 9, b'J', b'B', b'L', b' ', b'G', b'o']));
    r.d.core.pair(0, Address(low), r.now).unwrap();
    r.mgmt();
    r.feed(&also_ev(low, DEV));
    assert!(r.d.core.device(0, Address(low)).is_some(), "it stays where it is");
    let mut p = low.to_vec();
    p.push(2);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
    let asked = r.mgmt();
    let pair = asked.iter().find(|m| m[..2] == op::PAIR_DEVICE.to_le_bytes()).expect("the classic one is paired by itself");
    assert_eq!((&pair[6..12], pair[12]), (&DEV[..], 0));
    // it answers: the sound's channel is called for, and the first face let go of
    r.feed(&link_key_ev(1, DEV));
    let mut p = DEV.to_vec();
    p.push(0);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
    r.d.pump(r.now);
    assert!(r.mgmt().iter().any(|m| m[..2] == op::UNPAIR_DEVICE.to_le_bytes() && m[6..12] == low));
    r.at(r.now + 2 * crate::audio::LET_IT_BEGIN);
    assert!(matches!(r.d.audio.pop_io(), Some(SoundIo::Connect { peer, .. }) if peer.0 == DEV));
    let d = r.d.core.device(0, dev()).unwrap();
    assert_eq!((d.name.as_deref(), d.kind.group()), (Some("JBL Go"), crate::Group::Audio));
}

#[test]
fn a_mouse_that_tells_its_own_address_is_paired_once() {
    let mut r = Rig::new("mouse-also");
    let low = [9, 8, 7, 6, 5, 0x55];
    // flags, appearance: a mouse
    r.feed(&found(0, low, 2, -50, 0, &[3, 0x19, 0xC2, 0x03]));
    r.d.core.pair(0, Address(low), r.now).unwrap();
    r.mgmt();
    r.feed(&also_ev(low, DEV));
    let mut p = low.to_vec();
    p.push(2);
    r.feed(&cc(0, op::PAIR_DEVICE, 0, &p));
    assert!(!r.mgmt().iter().any(|m| m[..2] == op::PAIR_DEVICE.to_le_bytes()));
}
