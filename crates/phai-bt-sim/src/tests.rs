//! The simulator's pieces against the specification's byte layouts, and the controller's flows
//! with packets written by hand, on any machine.

use crate::att::{self, Db, Server};
use crate::controller::{supported_commands, Controller, Pairing, Remote, KNOWN};
use crate::hci::{self, Bdaddr, Packet, Reassembly};
use crate::{evdev, hid, l2cap, script, sdp, smp};
use std::collections::HashMap;

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A 128-bit value written most significant octet first (as the specification prints them), as
/// SMP carries it (least significant first).
fn le128(s: &str) -> [u8; 16] {
    let mut v: [u8; 16] = hex(s).try_into().unwrap();
    v.reverse();
    v
}

// ------------------------------------------------------------------ HCI packets

#[test]
fn hci_packets_read_as_the_uart_transport_lays_them_out() {
    // HCI_Reset: type 1, opcode 0x0C03 little endian, no parameters
    assert_eq!(hci::parse(&[0x01, 0x03, 0x0c, 0x00]), Ok(Packet::Command { opcode: 0x0c03, params: vec![] }));
    // Write Scan Enable (0x0C1A) with 1 byte
    assert_eq!(hci::parse(&[0x01, 0x1a, 0x0c, 0x01, 0x03]), Ok(Packet::Command { opcode: 0x0c1a, params: vec![3] }));
    // ACL: handle 0x0001, PB 10 (first, flushable), length 5
    let acl = [0x02, 0x01, 0x20, 0x05, 0x00, 1, 2, 3, 4, 5];
    assert_eq!(hci::parse(&acl), Ok(Packet::Acl { handle: 1, pb: hci::PB_FIRST, bc: 0, data: vec![1, 2, 3, 4, 5] }));
    assert_eq!(Packet::Acl { handle: 1, pb: hci::PB_FIRST, bc: 0, data: vec![1, 2, 3, 4, 5] }.encode(), acl);
    // lengths that do not agree are refused, not guessed
    assert!(hci::parse(&[0x01, 0x03, 0x0c, 0x01]).is_err());
    assert!(hci::parse(&[0x02, 0x01, 0x20, 0x05, 0x00, 1]).is_err());
    assert!(hci::parse(&[0x04, 0x0e]).is_err());
    assert!(hci::parse(&[]).is_err());
    assert_eq!(hci::opcode(0x03, 0x0003), 0x0c03);
    assert_eq!(hci::opcode(0x08, 0x000d), 0x200d);
}

#[test]
fn command_complete_and_status_as_vol4_part_e_7_7_14_and_15() {
    // Command Complete: event 0x0E, length, Num_HCI_Command_Packets, opcode, return parameters
    assert_eq!(hci::cmd_complete(0x0c03, &[0x00]), vec![0x04, 0x0e, 0x04, 0x01, 0x03, 0x0c, 0x00]);
    // Command Status: event 0x0F, length 4, status, Num_HCI_Command_Packets, opcode
    assert_eq!(hci::cmd_status(0x00, 0x0405), vec![0x04, 0x0f, 0x04, 0x00, 0x01, 0x05, 0x04]);
    // LE Meta: event 0x3E, subevent first
    assert_eq!(hci::le_meta(0x01, &[0xaa]), vec![0x04, 0x3e, 0x02, 0x01, 0xaa]);
    // Number Of Completed Packets: one handle, its count
    assert_eq!(hci::completed(0x0042, 1), vec![0x04, 0x13, 0x05, 0x01, 0x42, 0x00, 0x01, 0x00]);
}

#[test]
fn long_l2cap_frames_go_out_in_fragments_and_come_back_whole() {
    let payload: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
    let frags = hci::acl_frames(7, 0x0040, &payload);
    assert_eq!(frags.len(), 3, "2504 bytes in 1021-byte packets");
    let mut r = Reassembly::default();
    let mut whole = None;
    for (i, f) in frags.iter().enumerate() {
        let Ok(Packet::Acl { handle, pb, data, .. }) = hci::parse(f) else { panic!() };
        assert_eq!(handle, 7);
        assert_eq!(pb, if i == 0 { hci::PB_FIRST } else { hci::PB_CONTINUING });
        assert!(data.len() <= hci::ACL_MTU);
        whole = r.push(pb, &data);
    }
    assert_eq!(whole, Some((0x0040, payload)));
    // a continuation with nothing begun is dropped; a new start throws away a half frame
    let mut r = Reassembly::default();
    assert_eq!(r.push(hci::PB_CONTINUING, &[1, 2, 3]), None);
    assert_eq!(r.push(hci::PB_FIRST_NO_FLUSH, &[10, 0, 0x40, 0, 1, 2]), None);
    assert_eq!(r.push(hci::PB_FIRST_NO_FLUSH, &[2, 0, 0x41, 0, 9, 8]), Some((0x41, vec![9, 8])));
}

#[test]
fn addresses_are_written_most_significant_first_and_sent_least_first() {
    let a = Bdaddr::parse("02:50:48:41:49:4B").unwrap();
    assert_eq!(a.0, [0x4b, 0x49, 0x41, 0x48, 0x50, 0x02]);
    assert_eq!(a.to_string(), "02:50:48:41:49:4B");
    assert!(Bdaddr::parse("02:50:48:41:49").is_none());
    assert!(Bdaddr::parse("02:50:48:41:49:4G").is_none());
}

// ------------------------------------------------------------------ SDP

#[test]
fn data_elements_as_vol3_part_b_3() {
    // uint16 0x0100: type 1, size index 1
    assert_eq!(sdp::De::U16(0x0100).bytes(), vec![0x09, 0x01, 0x00]);
    // uint8, bool, uint32
    assert_eq!(sdp::De::U8(0x40).bytes(), vec![0x08, 0x40]);
    assert_eq!(sdp::De::Bool(true).bytes(), vec![0x28, 0x01]);
    assert_eq!(sdp::De::U32(0x0001_0000).bytes(), vec![0x0a, 0x00, 0x01, 0x00, 0x00]);
    // UUID-16 0x1124: type 3, size index 1
    assert_eq!(sdp::De::Uuid16(0x1124).bytes(), vec![0x19, 0x11, 0x24]);
    // text with an 8-bit length, sequence with an 8-bit length
    assert_eq!(sdp::De::Text(b"ab".to_vec()).bytes(), vec![0x25, 0x02, b'a', b'b']);
    assert_eq!(sdp::De::Seq(vec![sdp::De::U8(1)]).bytes(), vec![0x35, 0x02, 0x08, 0x01]);
    // a 300-byte text takes a 16-bit length
    assert_eq!(&sdp::De::Text(vec![0; 300]).bytes()[..3], &[0x26, 0x01, 0x2c]);
    // reading: UUIDs of 16, 32 and 128 bits are the same UUID on the Base UUID
    let (u16_, _) = sdp::read(&[0x19, 0x11, 0x24]).unwrap();
    let (u32_, _) = sdp::read(&[0x1a, 0x00, 0x00, 0x11, 0x24]).unwrap();
    let full = hex("0000112400001000800000805F9B34FB");
    let mut b = vec![0x1c];
    b.extend_from_slice(&full);
    let (u128_, n) = sdp::read(&b).unwrap();
    assert_eq!(n, 17);
    assert_eq!(u16_, u32_);
    assert_eq!(u16_, u128_);
    // a length past the end, nesting too deep: refused
    assert!(sdp::read(&[0x35, 0x05, 0x08]).is_none());
    let mut deep = Vec::new();
    for _ in 0..20 {
        deep.extend_from_slice(&[0x35, 0x00]);
    }
    let mut nested = vec![0x08, 0x01];
    for _ in 0..20 {
        let mut s = vec![0x35, nested.len() as u8];
        s.extend_from_slice(&nested);
        nested = s;
    }
    assert!(sdp::read(&nested).is_none());
}

/// ServiceSearchAttributeRequest (4.7.1): HID service, max bytes, attributes 0x0000-0xFFFF,
/// continuation state.
fn search(tid: u16, uuid: u16, max: u16, cont: &[u8]) -> Vec<u8> {
    let mut p = vec![0x35, 0x03, 0x19];
    p.extend_from_slice(&uuid.to_be_bytes());
    p.extend_from_slice(&max.to_be_bytes());
    p.extend_from_slice(&[0x35, 0x05, 0x0a, 0x00, 0x00, 0xff, 0xff]);
    p.extend_from_slice(cont);
    let mut v = vec![0x06];
    v.extend_from_slice(&tid.to_be_bytes());
    v.extend_from_slice(&(p.len() as u16).to_be_bytes());
    v.extend_from_slice(&p);
    v
}

fn keyboard_records() -> Vec<sdp::Record> {
    sdp::hid_records(&Remote::keyboard(Bdaddr::default(), "Kb").hid_info())
}

#[test]
fn sdp_answers_the_hid_record_whole_or_in_parts_with_continuation() {
    let recs = keyboard_records();
    let whole = sdp::answer(&recs, &search(1, 0x1124, 0xffff, &[0]));
    assert_eq!(whole[0], sdp::SEARCH_ATTR_RSP);
    assert_eq!(&whole[1..3], &[0, 1], "the transaction id comes back");
    let count = u16::from_be_bytes([whole[5], whole[6]]) as usize;
    let lists = &whole[7..7 + count];
    assert_eq!(whole[7 + count], 0, "no continuation");
    // one record's attribute list in the list of lists; the report descriptor inside it
    let (item, n) = sdp::read(lists).unwrap();
    assert_eq!(n, lists.len());
    let sdp::Item::Seq(records) = item else { panic!() };
    assert_eq!(records.len(), 1, "only the HID record has 0x1124");
    assert!(lists.windows(hid::KEYBOARD_MAP.len()).any(|w| w == hid::KEYBOARD_MAP));
    // the same in 16-byte parts, put back together
    let mut got = Vec::new();
    let mut cont = vec![0u8];
    for round in 0..100 {
        let r = sdp::answer(&recs, &search(round, 0x1124, 16, &cont));
        assert_eq!(r[0], sdp::SEARCH_ATTR_RSP, "{r:02x?}");
        let n = u16::from_be_bytes([r[5], r[6]]) as usize;
        assert!(n <= 16);
        got.extend_from_slice(&r[7..7 + n]);
        cont = r[7 + n..].to_vec();
        if cont == [0] {
            break;
        }
    }
    assert_eq!(got, lists);
    // Device ID record by its own UUID
    let pnp = sdp::answer(&recs, &search(2, 0x1200, 0xffff, &[0]));
    assert!(pnp.windows(3).any(|w| w == [0x09, 0x1d, 0x6b]), "VendorID 0x1D6B");
    // bad requests: an Error Response, never a panic
    assert_eq!(sdp::answer(&recs, &search(3, 0x1124, 0xffff, &[2, 0xff, 0xff]))[..2], [sdp::ERROR_RSP, 0]);
    assert_eq!(sdp::answer(&recs, &[0x06, 0, 4, 0, 9, 0x35])[0], sdp::ERROR_RSP);
    assert_eq!(sdp::answer(&recs, &[0x02, 0, 4, 0, 0])[0], sdp::ERROR_RSP);
    assert_eq!(sdp::answer(&recs, &[0x06])[0], sdp::ERROR_RSP);
    // no record with that UUID: an empty list of lists
    let none = sdp::answer(&recs, &search(4, 0x110b, 0xffff, &[0]));
    assert_eq!(&none[5..], &[0x00, 0x02, 0x35, 0x00, 0x00]);
}

// ------------------------------------------------------------------ L2CAP signalling

fn sig(code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    l2cap::Sig { code, id, data: data.to_vec() }.encode()
}

#[test]
fn l2cap_channels_open_as_vol3_part_a_4() {
    let mut s = l2cap::Signaling::new(&[0x0001, 0x0011, 0x0013]);
    // Information Request, extended features: success, no features (Basic mode only)
    let o = s.frame(&sig(l2cap::INFO_REQ, 1, &[0x02, 0x00]));
    assert_eq!(o.replies[0].encode(), sig(l2cap::INFO_RSP, 1, &[0x02, 0x00, 0x00, 0x00, 0, 0, 0, 0]));
    // Connection Request to PSM 0x0011 from the host's CID 0x0040
    let o = s.frame(&sig(l2cap::CONN_REQ, 2, &[0x11, 0x00, 0x40, 0x00]));
    let local = u16::from_le_bytes([o.replies[0].data[0], o.replies[0].data[1]]);
    assert!(local >= 0x0040);
    assert_eq!(o.replies[0].code, l2cap::CONN_RSP);
    assert_eq!(&o.replies[0].data[2..], &[0x40, 0x00, 0, 0, 0, 0], "source CID, success, no status");
    // this side's Configuration Request to the host's CID
    assert_eq!(o.replies[1].code, l2cap::CONF_REQ);
    assert_eq!(&o.replies[1].data, &[0x40, 0x00, 0x00, 0x00]);
    let my_id = o.replies[1].id;
    // the host's Configuration Request (MTU 672) to this side's CID: success to the host's CID
    let lb = local.to_le_bytes();
    let o = s.frame(&sig(l2cap::CONF_REQ, 3, &[lb[0], lb[1], 0, 0, 0x01, 0x02, 0xa0, 0x02]));
    assert_eq!(o.replies[0].encode(), sig(l2cap::CONF_RSP, 3, &[0x40, 0x00, 0, 0, 0, 0]));
    assert!(o.opened.is_empty(), "open only when both sides are configured");
    // the host's answer to this side's request
    let o = s.frame(&sig(l2cap::CONF_RSP, my_id, &[lb[0], lb[1], 0, 0, 0, 0]));
    assert_eq!(o.opened, vec![(0x0011, local)]);
    assert!(s.by_psm(0x0011).is_some());
    // a PSM the device does not serve
    let o = s.frame(&sig(l2cap::CONN_REQ, 4, &[0x19, 0x00, 0x41, 0x00]));
    assert_eq!(&o.replies[0].data[4..6], &[0x02, 0x00], "PSM not supported");
    // Disconnection Request: the same CIDs back, the channel gone
    let o = s.frame(&sig(l2cap::DISCONN_REQ, 5, &[lb[0], lb[1], 0x40, 0x00]));
    assert_eq!(o.replies[0].encode(), sig(l2cap::DISCONN_RSP, 5, &[lb[0], lb[1], 0x40, 0x00]));
    assert_eq!(o.closed, vec![(0x0011, local)]);
    assert!(s.by_psm(0x0011).is_none());
    // two commands in one C-frame; a cut one ends the reading; unknown codes are rejected
    let mut two = sig(l2cap::ECHO_REQ, 6, &[1]);
    two.extend(sig(0x7f, 7, &[]));
    two.extend_from_slice(&[0x08, 9, 0xff, 0x00]);
    let o = s.frame(&two);
    assert_eq!(o.replies.len(), 2);
    assert_eq!(o.replies[0].encode(), sig(l2cap::ECHO_RSP, 6, &[1]));
    assert_eq!(o.replies[1].encode(), sig(l2cap::COMMAND_REJECT, 7, &[0, 0]));
    // a Configuration Request to a CID that is not open: Command Reject, invalid CID
    let o = s.frame(&sig(l2cap::CONF_REQ, 8, &[0x99, 0x00, 0, 0]));
    assert_eq!(o.replies[0].code, l2cap::COMMAND_REJECT);
    assert_eq!(&o.replies[0].data[..2], &[0x02, 0x00]);
}

// ------------------------------------------------------------------ ATT and GATT

fn mouse_server() -> Server {
    Server::new(Db::mouse("M", hid::MOUSE_MAP, (1, 2, 3), 90))
}

#[test]
fn the_mouse_gatt_database_answers_as_vol3_part_f() {
    let mut s = mouse_server();
    // Exchange MTU: the server's 23
    assert_eq!(s.request(&[0x02, 0xf7, 0x00], false, false), Some(vec![0x03, 23, 0]));
    // Read By Group Type (primary services) from 1: GAP, Device Information, Battery, 6 bytes each
    let r = s.request(&[0x10, 0x01, 0x00, 0xff, 0xff, 0x00, 0x28], false, false).unwrap();
    assert_eq!(r[..2], [0x11, 6]);
    assert_eq!(&r[2..8], &[0x01, 0x00, 0x05, 0x00, 0x00, 0x18]);
    assert_eq!((r.len() - 2) % 6, 0);
    assert!(r.len() <= 23);
    // the HID service further on; past the end: Attribute Not Found
    let r = s.request(&[0x10, 0x0d, 0x00, 0xff, 0xff, 0x00, 0x28], false, false).unwrap();
    assert_eq!(&r[6..8], &[0x12, 0x18]);
    let end = s.db.attrs.len() as u16 + 1;
    let r = s.request(&[0x10, end as u8, 0x00, 0xff, 0xff, 0x00, 0x28], false, false).unwrap();
    assert_eq!(r, vec![0x01, 0x10, end as u8, 0x00, att::err::ATTRIBUTE_NOT_FOUND]);
    // the Report Map's handle, from the characteristic declarations
    let map = s.db.attrs.iter().find(|a| a.kind == 0x2a4b).unwrap().handle;
    let mb = map.to_le_bytes();
    // not encrypted, not paired: Insufficient Authentication; paired: Insufficient Encryption
    assert_eq!(s.request(&[0x0a, mb[0], mb[1]], false, false).unwrap()[4], att::err::INSUFFICIENT_AUTHENTICATION);
    assert_eq!(s.request(&[0x0a, mb[0], mb[1]], false, true).unwrap()[4], att::err::INSUFFICIENT_ENCRYPTION);
    // encrypted: Read then Read Blob give the whole map, 22 bytes at a time
    let mut got = s.request(&[0x0a, mb[0], mb[1]], true, true).unwrap()[1..].to_vec();
    assert_eq!(got.len(), 22);
    loop {
        let off = (got.len() as u16).to_le_bytes();
        let r = s.request(&[0x0c, mb[0], mb[1], off[0], off[1]], true, true).unwrap();
        assert_eq!(r[0], 0x0d);
        got.extend_from_slice(&r[1..]);
        if r.len() < 23 {
            break;
        }
    }
    assert_eq!(got, hid::MOUSE_MAP);
    // an offset past the end
    assert_eq!(s.request(&[0x0c, mb[0], mb[1], 0xff, 0x00], true, true).unwrap()[4], att::err::INVALID_OFFSET);
    // notifications only once the CCCD is written; a CCCD takes 2 bytes
    let (h, c) = (s.db.report, s.db.report_cccd);
    assert!(s.notify(h, c, &[0, 5, 0, 0]).is_none());
    let cb = c.to_le_bytes();
    assert_eq!(s.request(&[0x12, cb[0], cb[1], 1], true, true).unwrap()[4], att::err::INVALID_LENGTH);
    assert_eq!(s.request(&[0x12, cb[0], cb[1], 1, 0], true, true), Some(vec![0x13]));
    let hb = h.to_le_bytes();
    assert_eq!(s.notify(h, c, &[0, 5, 0, 0]), Some(vec![0x1b, hb[0], hb[1], 0, 5, 0, 0]));
    // a write to something not writable; a command gets no answer; an unknown request is refused
    assert_eq!(s.request(&[0x12, mb[0], mb[1], 1], true, true).unwrap()[4], att::err::WRITE_NOT_PERMITTED);
    assert_eq!(s.request(&[0x52, mb[0], mb[1], 1], true, true), None);
    assert_eq!(s.request(&[0x20, 0, 0], true, true).unwrap()[4], att::err::REQUEST_NOT_SUPPORTED);
    // Find Information on the report's descriptors: CCCD and Report Reference
    let r = s.request(&[0x04, cb[0], cb[1], cb[0] + 1, cb[1]], true, true).unwrap();
    assert_eq!(&r[..2], &[0x05, 0x01]);
    assert_eq!(&r[4..6], &[0x02, 0x29]);
    assert_eq!(&r[8..10], &[0x08, 0x29]);
    // a 128-bit type on the Base UUID reads as its 16-bit one
    let mut by128 = vec![0x08, 0x01, 0x00, 0xff, 0xff];
    by128.extend_from_slice(&le128("00002A4B00001000800000805F9B34FB"));
    assert_eq!(s.request(&by128, true, true).unwrap()[0], 0x09);
    // nonsense: never a panic
    for p in [&[][..], &[0x0a], &[0x10, 1], &[0x08, 5, 0, 1, 0, 0x03], &[0x02], &[0x12, 0xff, 0xff, 1]] {
        let _ = s.request(p, true, true);
    }
}

// ------------------------------------------------------------------ SMP

#[test]
fn c1_and_s1_as_the_examples_of_vol3_part_h_2_2_3_and_2_2_4() {
    // c1's example: k 0, r 5783D52156AD6F0E6388274EC6702EE0, pres 05000800000302,
    // preq 07071000000101, iat 1, ia A1A2A3A4A5A6, rat 0, ra B1B2B3B4B5B6
    let r = le128("5783D52156AD6F0E6388274EC6702EE0");
    let mut preq: [u8; 7] = hex("07071000000101").try_into().unwrap();
    preq.reverse();
    let mut pres: [u8; 7] = hex("05000800000302").try_into().unwrap();
    pres.reverse();
    let mut ia: [u8; 6] = hex("A1A2A3A4A5A6").try_into().unwrap();
    ia.reverse();
    let mut ra: [u8; 6] = hex("B1B2B3B4B5B6").try_into().unwrap();
    ra.reverse();
    let c = smp::c1(&[0; 16], &r, &preq, &pres, 1, &ia, 0, &ra);
    assert_eq!(c, le128("1E1E3FEF878988EAD2A74DC5BEF13B86"));
    // s1's example: r1 000F0E0D0C0B0A091122334455667788, r2 010203040506070899AABBCCDDEEFF00
    let s = smp::s1(&[0; 16], &le128("000F0E0D0C0B0A091122334455667788"), &le128("010203040506070899AABBCCDDEEFF00"));
    assert_eq!(s, le128("9A1FE1F0E8B0F49B5B4216AE796DA062"));
}

#[test]
fn the_mouse_pairs_as_a_legacy_just_works_responder() {
    let ia = (0u8, [1, 2, 3, 4, 5, 6]);
    let ra = (0u8, [7, 8, 9, 10, 11, 12]);
    let srand = [0x55u8; 16];
    let mut m = smp::Responder::new(ia, ra, srand);
    // the host's Pairing Request: KeyboardDisplay, bonding + MITM + SC, 16, keys EncKey|IdKey both ways
    let preq = [0x01, 0x04, 0x00, 0x2d, 0x10, 0x03, 0x03];
    let smp::Step::Send(pres) = m.pdu(&preq) else { panic!() };
    assert_eq!(pres, vec![0x02, 0x03, 0x00, 0x01, 0x10, 0x00, 0x01], "NoInputNoOutput, bonding only, no initiator keys, its LTK");
    // the host's confirm, made as the host makes it
    let mrand = [0x33u8; 16];
    let preq7: [u8; 7] = preq;
    let pres7: [u8; 7] = pres.clone().try_into().unwrap();
    let mconfirm = smp::c1(&[0; 16], &mrand, &preq7, &pres7, ia.0, &ia.1, ra.0, &ra.1);
    let mut p = vec![0x03];
    p.extend_from_slice(&mconfirm);
    let smp::Step::Send(sconf) = m.pdu(&p) else { panic!() };
    assert_eq!(sconf[1..], smp::c1(&[0; 16], &srand, &preq7, &pres7, ia.0, &ia.1, ra.0, &ra.1));
    let mut p = vec![0x04];
    p.extend_from_slice(&mrand);
    assert_eq!(m.pdu(&p), smp::Step::Send([&[0x04][..], &srand].concat()));
    assert_eq!(m.stk(), Some(smp::s1(&[0; 16], &srand, &mrand)));
    let ltk = smp::Ltk { ltk: [9; 16], ediv: 0x1234, rand: [7; 8] };
    let keys = m.encrypted(ltk);
    assert_eq!(keys[0], [&[0x06][..], &[9; 16]].concat());
    assert_eq!(keys[1], vec![0x07, 0x34, 0x12, 7, 7, 7, 7, 7, 7, 7, 7]);
    assert!(!m.pairing());
    // a host whose random does not match its confirm is refused with Confirm Value Failed
    let mut m = smp::Responder::new(ia, ra, srand);
    let _ = m.pdu(&preq);
    let _ = m.pdu(&p.iter().map(|_| 0u8).enumerate().map(|(i, _)| if i == 0 { 3 } else { 0 }).collect::<Vec<_>>());
    assert!(matches!(m.pdu(&p), smp::Step::Failed(ref f, _) if f == &vec![0x05, 0x04]));
    // out of turn
    let mut m = smp::Responder::new(ia, ra, srand);
    assert!(matches!(m.pdu(&p), smp::Step::Failed(..)));
    assert!(matches!(m.pdu(&[0x01, 1]), smp::Step::Failed(..)));
}

// ------------------------------------------------------------------ the controller

struct Rig {
    c: Controller,
    now: u64,
}

const KB: &str = "02:50:48:41:49:4B";
const MOUSE: &str = "02:50:48:41:49:4D";

impl Rig {
    fn new() -> Rig {
        let mut c = Controller::new(Bdaddr::parse("02:50:48:41:49:00").unwrap(), 42);
        c.remotes.push(Remote::keyboard(Bdaddr::parse(KB).unwrap(), "Kb"));
        c.remotes.push(Remote::mouse(Bdaddr::parse(MOUSE).unwrap(), "Mouse"));
        Rig { c, now: 1000 }
    }

    fn cmd(&mut self, opcode: u16, params: &[u8]) -> Vec<Packet> {
        self.c.feed(&Packet::Command { opcode, params: params.to_vec() }.encode(), self.now);
        self.run(0)
    }

    fn acl(&mut self, handle: u16, cid: u16, payload: &[u8]) -> Vec<Packet> {
        for f in hci::acl_frames(handle, cid, payload) {
            self.c.feed(&f, self.now);
        }
        self.run(0)
    }

    /// Everything the controller sends in the next `ms`.
    fn run(&mut self, ms: u64) -> Vec<Packet> {
        let end = self.now + ms.max(2000);
        let mut v = Vec::new();
        while self.now <= end {
            self.c.tick(self.now);
            while let Some(p) = self.c.pop_due(self.now) {
                v.push(hci::parse(&p).unwrap());
            }
            self.now += 5;
        }
        v
    }
}

fn events(v: &[Packet]) -> Vec<(u8, Vec<u8>)> {
    v.iter().filter_map(|p| if let Packet::Event { code, params } = p { Some((*code, params.clone())) } else { None }).collect()
}

fn complete_of(v: &[Packet], opcode: u16) -> Vec<u8> {
    events(v).into_iter().find(|(c, p)| *c == 0x0e && u16::from_le_bytes([p[1], p[2]]) == opcode).map(|(_, p)| p[3..].to_vec()).unwrap_or_else(|| panic!("no Command Complete of 0x{opcode:04x}: {v:?}"))
}

/// L2CAP payloads to the host on `handle`, by CID.
fn l2(v: &[Packet]) -> Vec<(u16, Vec<u8>)> {
    let mut r = Reassembly::default();
    v.iter().filter_map(|p| if let Packet::Acl { pb, data, .. } = p { r.push(*pb, data) } else { None }).collect()
}

#[test]
fn the_controller_answers_what_a_host_asks_at_power_on() {
    let mut r = Rig::new();
    assert_eq!(complete_of(&r.cmd(0x0c03, &[]), 0x0c03), vec![0]);
    // Read Local Version Information: status, HCI 4.2, revision, LMP 4.2, company, subversion
    assert_eq!(complete_of(&r.cmd(0x1001, &[]), 0x1001), vec![0, 0x08, 0, 0, 0x08, 0xf1, 0x05, 0, 0]);
    assert_eq!(complete_of(&r.cmd(0x1009, &[]), 0x1009), vec![0, 0x00, 0x49, 0x41, 0x48, 0x50, 0x02]);
    // Read Buffer Size: ACL 1021 bytes, SCO 64, 8 and 8 packets
    assert_eq!(complete_of(&r.cmd(0x1005, &[]), 0x1005), vec![0, 0xfd, 0x03, 64, 8, 0, 8, 0]);
    let feats = complete_of(&r.cmd(0x1003, &[]), 0x1003);
    assert_eq!(feats[1 + 4] & 0x60, 0x40, "LE supported, BR/EDR supported");
    assert_eq!(feats[1 + 6] & 0x08, 0x08, "Secure Simple Pairing");
    // page 1 follows what the host wrote: SSP host support once Write Simple Pairing Mode said so
    assert_eq!(complete_of(&r.cmd(0x1004, &[1]), 0x1004), vec![0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    r.cmd(0x0c56, &[1]);
    r.cmd(0x0c6d, &[1, 0]);
    assert_eq!(complete_of(&r.cmd(0x1004, &[1]), 0x1004)[3], 0x03);
    // Supported Commands: 64 octets, the bits of the spec's table (Reset 5.7, Read BD_ADDR
    // 15.1, Inquiry 0.0, LE Rand 27.7, Read Encryption Key Size 20.4)
    let t = complete_of(&r.cmd(0x1002, &[]), 0x1002);
    assert_eq!(t.len(), 65);
    let has = |o: usize, b: u8| t[1 + o] & (1 << b) != 0;
    assert!(has(5, 7) && has(15, 1) && has(0, 0) && has(27, 7) && has(20, 4));
    assert!(!has(29, 5), "Read Local Supported Codecs is not claimed");
    assert_eq!(supported_commands().iter().map(|b| b.count_ones()).sum::<u32>() as usize, KNOWN.len(), "one bit per command, none shared");
    // a name written comes back; an unknown command is Unknown HCI Command, not silence
    let mut name = vec![0u8; 248];
    name[..4].copy_from_slice(b"Phai");
    r.cmd(0x0c13, &name);
    assert_eq!(&complete_of(&r.cmd(0x0c14, &[]), 0x0c14)[1..5], b"Phai");
    assert_eq!(complete_of(&r.cmd(0xfc01, &[1, 2]), 0xfc01), vec![0x01]);
    assert_eq!(r.c.unknown, vec![0xfc01]);
    // a known command with too few parameters: Invalid HCI Command Parameters
    assert_eq!(complete_of(&r.cmd(0x0c1a, &[]), 0x0c1a), vec![0x12]);
    // Host Number Of Completed Packets has no answer at all (7.3.40)
    assert!(r.cmd(0x0c35, &[1, 1, 0, 1, 0]).is_empty());
}

#[test]
fn an_inquiry_finds_the_keyboard_with_its_extended_inquiry_response() {
    let mut r = Rig::new();
    r.cmd(0x0c45, &[2]);
    let out = r.cmd(0x0401, &[0x33, 0x8b, 0x9e, 0x04, 0x00]);
    let ev = events(&out);
    assert_eq!(ev[0], (0x0f, vec![0, 1, 0x01, 0x04]), "Command Status first");
    let (code, p) = ev.iter().find(|(c, _)| *c == 0x2f).unwrap().clone();
    assert_eq!(code, 0x2f);
    assert_eq!(p.len(), 255, "1 + 6 + 1 + 1 + 3 + 2 + 1 + 240");
    assert_eq!(p[0], 1);
    assert_eq!(&p[1..7], &Bdaddr::parse(KB).unwrap().0);
    assert_eq!(&p[9..12], &[0x40, 0x05, 0x00], "Class of Device: peripheral, keyboard");
    assert_eq!(&p[15..19], &[3, 0x09, b'K', b'b'], "EIR: Complete Local Name");
    assert!(ev.iter().any(|(c, p)| *c == 0x01 && p == &[0]), "Inquiry Complete");
    // an Inquiry Cancel ends it with no Inquiry Complete after
    r.cmd(0x0401, &[0x33, 0x8b, 0x9e, 0x04, 0x00]);
    let out = r.cmd(0x0402, &[]);
    assert!(!events(&out).iter().any(|(c, _)| *c == 0x01));
}

/// The keyboard connected on handle 1 (Create Connection), its features asked.
fn connect_keyboard(r: &mut Rig) -> u16 {
    r.cmd(0x0c56, &[1]);
    let mut p = Bdaddr::parse(KB).unwrap().0.to_vec();
    p.extend_from_slice(&[0x18, 0xcc, 0x01, 0x00, 0x00, 0x00, 0x01]);
    let ev = events(&r.cmd(0x0405, &p));
    let (_, cc) = ev.iter().find(|(c, _)| *c == 0x03).unwrap();
    assert_eq!(cc[0], 0);
    assert_eq!(&cc[3..9], &Bdaddr::parse(KB).unwrap().0);
    assert_eq!(&cc[9..], &[0x01, 0x00], "ACL, not encrypted");
    u16::from_le_bytes([cc[1], cc[2]])
}

#[test]
fn the_keyboard_pairs_just_works_with_the_events_of_secure_simple_pairing() {
    let mut r = Rig::new();
    let h = connect_keyboard(&mut r);
    let hb = h.to_le_bytes();
    let a = Bdaddr::parse(KB).unwrap().0;
    // remote features page 1: Secure Simple Pairing (Host Support)
    let ev = events(&r.cmd(0x041c, &[hb[0], hb[1], 1]));
    assert_eq!(ev[1], (0x23, vec![0, hb[0], hb[1], 1, 1, 0x01, 0, 0, 0, 0, 0, 0, 0]));
    // Authentication Requested: Link Key Request
    let ev = events(&r.cmd(0x0411, &hb));
    assert_eq!(ev[1], (0x17, a.to_vec()));
    // no key: IO Capability Request
    let ev = events(&r.cmd(0x040c, &a));
    assert_eq!(ev[1], (0x31, a.to_vec()));
    // the host is DisplayYesNo with MITM, general bonding
    let mut p = a.to_vec();
    p.extend_from_slice(&[0x01, 0x00, 0x05]);
    let ev = events(&r.cmd(0x042b, &p));
    assert_eq!(ev[1], (0x32, [&a[..], &[0x03, 0x00, 0x04]].concat()), "the keyboard: NoInputNoOutput, general bonding");
    assert_eq!(ev[2].0, 0x33, "User Confirmation Request");
    let ev = events(&r.cmd(0x042c, &a));
    let codes: Vec<u8> = ev.iter().map(|e| e.0).collect();
    assert_eq!(codes, vec![0x0e, 0x36, 0x18, 0x06], "complete, Simple Pairing Complete, Link Key Notification, Authentication Complete");
    assert_eq!(ev[2].1[22], 0x04, "an unauthenticated combination key (P-192)");
    assert_eq!(ev[3].1, vec![0, hb[0], hb[1]]);
    let key = ev[2].1[6..22].to_vec();
    // encryption, then the same key accepted next time and another refused
    let ev = events(&r.cmd(0x0413, &[hb[0], hb[1], 1]));
    assert_eq!(ev[1], (0x08, vec![0, hb[0], hb[1], 1]));
    r.cmd(0x0411, &hb);
    let mut p = a.to_vec();
    p.extend_from_slice(&key);
    assert_eq!(events(&r.cmd(0x040b, &p))[1], (0x06, vec![0, hb[0], hb[1]]));
    r.cmd(0x0411, &hb);
    let mut p = a.to_vec();
    p.extend_from_slice(&[0xee; 16]);
    assert_eq!(events(&r.cmd(0x040b, &p))[1], (0x06, vec![0x06, hb[0], hb[1]]), "PIN or Key Missing");
    // a confirm refused by the host ends the pairing with Authentication Failure
    r.c.forget(crate::controller::Kind::Keyboard);
    r.cmd(0x0411, &hb);
    r.cmd(0x040c, &a);
    let mut p = a.to_vec();
    p.extend_from_slice(&[0x01, 0x00, 0x05]);
    r.cmd(0x042b, &p);
    let ev = events(&r.cmd(0x042d, &a));
    assert!(ev.contains(&(0x06, vec![0x05, hb[0], hb[1]])));
}

#[test]
fn a_keyboard_with_keys_pairs_by_passkey_entry_the_host_showing_the_number() {
    let mut r = Rig::new();
    r.c.remotes[0].pairing = Pairing::Passkey;
    let h = connect_keyboard(&mut r);
    let hb = h.to_le_bytes();
    let a = Bdaddr::parse(KB).unwrap().0;
    r.cmd(0x0411, &hb);
    r.cmd(0x040c, &a);
    let mut p = a.to_vec();
    p.extend_from_slice(&[0x04, 0x00, 0x05]); // KeyboardDisplay
    let ev = events(&r.cmd(0x042b, &p));
    assert_eq!(ev[1].1[6], 0x02, "the keyboard: KeyboardOnly");
    let notify = ev.iter().find(|e| e.0 == 0x3b).unwrap();
    assert!(u32::from_le_bytes(notify.1[6..10].try_into().unwrap()) < 1_000_000);
    let presses: Vec<u8> = ev.iter().filter(|e| e.0 == 0x3c).map(|e| e.1[6]).collect();
    assert_eq!(presses, vec![0, 1, 1, 1, 1, 1, 1, 4], "started, six digits, completed");
    let key = ev.iter().find(|e| e.0 == 0x18).unwrap();
    assert_eq!(key.1[22], 0x05, "an authenticated combination key");
    assert_eq!(ev.last().unwrap().0, 0x06);
    // the host a KeyboardOnly too: it is asked for the passkey
    let mut r = Rig::new();
    r.c.remotes[0].pairing = Pairing::Passkey;
    let hb = connect_keyboard(&mut r).to_le_bytes();
    r.cmd(0x0411, &hb);
    r.cmd(0x040c, &a);
    let mut p = a.to_vec();
    p.extend_from_slice(&[0x02, 0x00, 0x05]);
    assert_eq!(events(&r.cmd(0x042b, &p))[2], (0x34, a.to_vec()));
    let mut p = a.to_vec();
    p.extend_from_slice(&123456u32.to_le_bytes());
    assert_eq!(events(&r.cmd(0x042e, &p)).last().unwrap().0, 0x06);
}

#[test]
fn the_keyboard_serves_sdp_and_hidp_over_acl_and_types() {
    let mut r = Rig::new();
    let h = connect_keyboard(&mut r);
    // every ACL packet from the host is counted as sent (Number Of Completed Packets)
    let out = r.acl(h, 1, &sig(l2cap::INFO_REQ, 1, &[0x02, 0x00]));
    assert!(events(&out).iter().any(|e| e == &(0x13, vec![1, h as u8, (h >> 8) as u8, 1, 0])));
    assert_eq!(l2(&out)[0], (1, sig(l2cap::INFO_RSP, 1, &[0x02, 0x00, 0, 0, 0, 0, 0, 0])));
    // SDP on PSM 1, then the record
    let open = |r: &mut Rig, psm: u16, host_cid: u16| -> u16 {
        let pb = psm.to_le_bytes();
        let cb = host_cid.to_le_bytes();
        let out = l2(&r.acl(h, 1, &sig(l2cap::CONN_REQ, 2, &[pb[0], pb[1], cb[0], cb[1]])));
        let local = u16::from_le_bytes([out[0].1[4], out[0].1[5]]);
        let conf_id = out[1].1[1];
        let lb = local.to_le_bytes();
        r.acl(h, 1, &sig(l2cap::CONF_REQ, 3, &[lb[0], lb[1], 0, 0]));
        r.acl(h, 1, &sig(l2cap::CONF_RSP, conf_id, &[lb[0], lb[1], 0, 0, 0, 0]));
        local
    };
    let sdp_cid = open(&mut r, 1, 0x0040);
    let out = l2(&r.acl(h, sdp_cid, &search(9, 0x1124, 0xffff, &[0])));
    assert_eq!(out[0].0, 0x0040, "the answer goes to the host's CID");
    assert_eq!(out[0].1[0], sdp::SEARCH_ATTR_RSP);
    // typing needs the interrupt channel
    assert!(r.c.type_text("ok", r.now).is_err());
    let ctrl = open(&mut r, 0x11, 0x0041);
    let intr = open(&mut r, 0x13, 0x0042);
    assert!(r.c.keyboard_ready());
    let now = r.now;
    assert_eq!(r.c.type_text("ok", now), Ok(4));
    let reports: Vec<Vec<u8>> = l2(&r.run(0)).into_iter().filter(|(c, _)| *c == 0x0042).map(|(_, p)| p).collect();
    let up = vec![0xa1, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(reports, vec![vec![0xa1, 0, 0, 0x12, 0, 0, 0, 0, 0], up.clone(), vec![0xa1, 0, 0, 0x0e, 0, 0, 0, 0, 0], up], "DATA | Input, 'o' and 'k' pressed and let go");
    // HIDP control: SET_REPORT gets a handshake, GET_PROTOCOL the report protocol
    assert_eq!(l2(&r.acl(h, ctrl, &[0x52, 0x01])), vec![(0x0041, vec![0x00])]);
    assert_eq!(l2(&r.acl(h, ctrl, &[0x60])), vec![(0x0041, vec![0xa0, 0x01])]);
    assert_eq!(l2(&r.acl(h, ctrl, &[0x15])), vec![], "virtual cable unplug: no answer");
    // the LEDs the host sets on the interrupt channel
    r.acl(h, intr, &[0xa2, 0x02]);
    assert_eq!(r.c.leds, Some(0x02));
    // switched off: the link drops as Remote User Terminated Connection
    let now = r.now;
    r.c.power_off(crate::controller::Kind::Keyboard, now);
    let ev = events(&r.run(0));
    assert!(ev.contains(&(0x05, vec![0, h as u8, (h >> 8) as u8, 0x13])));
    assert!(!r.c.connected(crate::controller::Kind::Keyboard));
    // and it is not found or reached while off
    let mut p = Bdaddr::parse(KB).unwrap().0.to_vec();
    p.extend_from_slice(&[0x18, 0xcc, 0x01, 0x00, 0x00, 0x00, 0x01]);
    let ev = events(&r.cmd(0x0405, &p));
    assert_eq!(ev.iter().find(|e| e.0 == 0x03).unwrap().1[0], 0x04, "Page Timeout");
}

#[test]
fn the_mouse_advertises_connects_pairs_and_notifies_over_le() {
    let mut r = Rig::new();
    // an active scan: ADV_IND and SCAN_RSP for the mouse, nothing for the classic keyboard
    r.cmd(0x200b, &[0x01, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00]);
    let out = r.cmd(0x200c, &[0x01, 0x00]);
    let adv: Vec<Vec<u8>> = events(&out).into_iter().filter(|(c, p)| *c == 0x3e && p[0] == 0x02).map(|e| e.1).collect();
    assert!(adv.len() >= 2);
    assert_eq!(adv[0][2], 0x00, "ADV_IND");
    assert_eq!(adv[1][2], 0x04, "SCAN_RSP");
    assert_eq!(&adv[0][4..10], &Bdaddr::parse(MOUSE).unwrap().0);
    let data = &adv[0][11..11 + adv[0][10] as usize];
    assert!(data.windows(4).any(|w| w == [3, 0x19, 0xc2, 0x03]), "appearance Mouse");
    assert!(data.len() <= 31);
    r.cmd(0x200c, &[0x00, 0x00]);
    // LE Create Connection to the mouse, own address public
    let mut p = vec![0x60, 0x00, 0x30, 0x00, 0x00, 0x00];
    p.extend_from_slice(&Bdaddr::parse(MOUSE).unwrap().0);
    p.extend_from_slice(&[0x00, 0x18, 0x00, 0x28, 0x00, 0x00, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(p.len(), 25);
    let ev = events(&r.cmd(0x200d, &p));
    let cc = ev.iter().find(|(c, p)| *c == 0x3e && p[0] == 0x01).unwrap().1.clone();
    assert_eq!(cc.len(), 19);
    assert_eq!(cc[1], 0);
    let h = u16::from_le_bytes([cc[2], cc[3]]);
    assert_eq!(cc[4], 0x00, "this side is central");
    // ATT before encryption: the HID service's values are refused
    let mb = 0x0011u16.to_le_bytes();
    let out = l2(&r.acl(h, 4, &[0x0a, mb[0], mb[1]]));
    assert_eq!(out[0], (4, vec![0x01, 0x0a, mb[0], mb[1], att::err::INSUFFICIENT_AUTHENTICATION]));
    // SMP as the host does it
    let preq = [0x01u8, 0x04, 0x00, 0x2d, 0x10, 0x00, 0x01];
    let out = l2(&r.acl(h, 6, &preq));
    let pres: [u8; 7] = out[0].1.clone().try_into().unwrap();
    let ia = (0u8, Bdaddr::parse("02:50:48:41:49:00").unwrap().0);
    let ra = (0u8, Bdaddr::parse(MOUSE).unwrap().0);
    let mrand = [0x21u8; 16];
    let mconf = smp::c1(&[0; 16], &mrand, &preq, &pres, ia.0, &ia.1, ra.0, &ra.1);
    let sconf = l2(&r.acl(h, 6, &[&[0x03][..], &mconf].concat()))[0].1.clone();
    let srand = l2(&r.acl(h, 6, &[&[0x04][..], &mrand].concat()))[0].1[1..].to_vec();
    let srand: [u8; 16] = srand.try_into().unwrap();
    assert_eq!(sconf[1..], smp::c1(&[0; 16], &srand, &preq, &pres, ia.0, &ia.1, ra.0, &ra.1), "the mouse's confirm checks out");
    // a key that is not the STK is refused; the STK encrypts, and the LTK follows
    let hb = h.to_le_bytes();
    let mut p = vec![hb[0], hb[1]];
    p.extend_from_slice(&[0; 10]);
    p.extend_from_slice(&[0xab; 16]);
    let mut stk_try = p.clone();
    let ev = events(&r.cmd(0x2019, &p));
    assert_eq!(ev.iter().find(|e| e.0 == 0x08).unwrap().1[0], 0x06);
    // (the refused try ended nothing: the pairing still waits for its STK)
    let stk = smp::s1(&[0; 16], &srand, &mrand);
    stk_try[12..].copy_from_slice(&stk);
    let out = r.cmd(0x2019, &stk_try);
    assert!(events(&out).contains(&(0x08, vec![0, hb[0], hb[1], 1])));
    let keys = l2(&out);
    assert_eq!(keys[0].1[0], 0x06, "Encryption Information");
    assert_eq!(keys[1].1[0], 0x07, "Master Identification");
    let ltk = keys[0].1[1..].to_vec();
    let ediv_rand = keys[1].1[1..].to_vec();
    // encrypted: the Report Map reads; reports go out once their CCCD is on
    assert_eq!(l2(&r.acl(h, 4, &[0x0a, mb[0], mb[1]]))[0].1[0], 0x0b);
    let now = r.now;
    assert!(r.c.mouse(0, 1, 1, now).is_err());
    let cccd = r.c.remotes[1].gatt.as_ref().unwrap().db.report_cccd.to_le_bytes();
    r.acl(h, 4, &[0x12, cccd[0], cccd[1], 1, 0]);
    assert!(r.c.mouse_ready());
    let now = r.now;
    r.c.mouse(1, 5, -3, now).unwrap();
    let n = l2(&r.run(0));
    let report = r.c.remotes[1].gatt.as_ref().unwrap().db.report.to_le_bytes();
    assert_eq!(n[0], (4, vec![0x1b, report[0], report[1], 1, 5, 0xfd, 0]));
    // the next connection is encrypted with the LTK it handed out, and nothing else
    let mut p = vec![hb[0], hb[1]];
    p.extend_from_slice(&ediv_rand[2..]);
    p.extend_from_slice(&ediv_rand[..2]);
    p.extend_from_slice(&ltk);
    assert!(events(&r.cmd(0x2019, &p)).contains(&(0x08, vec![0, hb[0], hb[1], 1])));
    r.c.forget(crate::controller::Kind::Mouse);
    assert_eq!(events(&r.cmd(0x2019, &p)).iter().find(|e| e.0 == 0x08).unwrap().1[0], 0x06, "a mouse that forgot refuses it");
}

#[test]
fn a_connection_to_the_accept_list_waits_for_the_device_and_can_be_cancelled() {
    let mut r = Rig::new();
    r.c.power_off(crate::controller::Kind::Mouse, 0);
    let mut e = vec![0x00];
    e.extend_from_slice(&Bdaddr::parse(MOUSE).unwrap().0);
    r.cmd(0x2011, &e);
    let mut p = vec![0x60, 0x00, 0x30, 0x00, 0x01, 0x00];
    p.extend_from_slice(&[0; 6]);
    p.extend_from_slice(&[0x00, 0x18, 0x00, 0x28, 0x00, 0x00, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x00, 0x00]);
    let ev = events(&r.cmd(0x200d, &p));
    assert!(!ev.iter().any(|(c, p)| *c == 0x3e && p[0] == 0x01), "nobody to connect to yet");
    assert_eq!(events(&r.cmd(0x200d, &p))[0], (0x0f, vec![0x0c, 1, 0x0d, 0x20]), "a second one is Command Disallowed");
    let ev = events(&r.cmd(0x200e, &[]));
    assert!(ev.iter().any(|(c, p)| *c == 0x3e && p[0] == 0x01 && p[1] == 0x02), "cancelled: Unknown Connection Identifier");
    // with the mouse back in range, the next one connects by itself
    r.c.power_on(crate::controller::Kind::Mouse);
    let ev = events(&r.cmd(0x200d, &p));
    assert!(ev.iter().any(|(c, p)| *c == 0x3e && p[0] == 0x01 && p[1] == 0x00));
}

#[test]
fn a_host_that_never_reads_cannot_make_the_queue_grow_without_end() {
    let mut r = Rig::new();
    for _ in 0..10_000 {
        r.c.feed(&Packet::Command { opcode: 0x0c03, params: vec![] }.encode(), 0);
    }
    let mut n = 0;
    while r.c.pop_due(10).is_some() {
        n += 1;
    }
    assert!(n <= crate::controller::MAX_QUEUE);
    // and garbage from it is said, not a panic
    for b in [&[][..], &[0x01], &[0x02, 0, 0], &[0x04, 0x0e, 0x01, 0x00], &[0x09, 1, 2], &[0xff, 1]] {
        r.c.feed(b, 0);
    }
}

// ------------------------------------------------------------------ HID, evdev, scenarios

#[test]
fn keys_become_hid_usages_and_the_kernels_key_codes() {
    assert_eq!(hid::usage('a'), Some((0x04, false)));
    assert_eq!(hid::usage('Z'), Some((0x1d, true)));
    assert_eq!(hid::usage('0'), Some((0x27, false)));
    assert_eq!(hid::usage('ก'), None);
    // linux/input-event-codes.h: KEY_A 30, KEY_Z 44, KEY_1 2, KEY_0 11, KEY_ENTER 28, KEY_SPACE 57
    assert_eq!(hid::linux_key(0x04), Some(30));
    assert_eq!(hid::linux_key(0x1d), Some(44));
    assert_eq!(hid::linux_key(0x1e), Some(2));
    assert_eq!(hid::linux_key(0x27), Some(11));
    assert_eq!(hid::linux_key(0x28), Some(28));
    assert_eq!(hid::linux_key(0x2c), Some(57));
    assert_eq!(hid::expected_keys("ok"), Some(vec![24, 37]));
    let r = hid::type_reports("Ok").unwrap();
    assert_eq!(r[0], [hid::MOD_LEFT_SHIFT, 0, 0x12, 0, 0, 0, 0, 0]);
    assert_eq!(r[1], [0; 8]);
    assert_eq!(hid::type_reports("o~"), Err('~'));
    // the descriptors are whole: collections closed, every item's data present
    for map in [hid::KEYBOARD_MAP, hid::MOUSE_MAP] {
        let (mut i, mut depth) = (0, 0i32);
        while i < map.len() {
            let size = [0, 1, 2, 4][(map[i] & 3) as usize];
            match map[i] & 0xfc {
                0xa0 => depth += 1,
                0xc0 => depth -= 1,
                _ => {}
            }
            i += 1 + size;
        }
        assert_eq!((i, depth), (map.len(), 0));
    }
}

#[test]
fn the_kernels_input_device_list_is_read() {
    let text = "I: Bus=0011 Vendor=0001 Product=0001 Version=ab41\nN: Name=\"AT Translated Set 2 keyboard\"\nP: Phys=isa0060/serio0/input0\nH: Handlers=sysrq kbd event0 leds\n\nI: Bus=0005 Vendor=1d6b Product=0b70 Version=0100\nN: Name=\"แป้นพิมพ์จำลอง Phai Sim Keyboard\"\nP: Phys=02:50:48:41:49:00\nU: Uniq=02:50:48:41:49:4b\nH: Handlers=sysrq kbd leds event6\nB: EV=120013\n";
    let d = evdev::parse_devices(text);
    assert_eq!(d.len(), 2);
    assert_eq!(d[1].name, "แป้นพิมพ์จำลอง Phai Sim Keyboard");
    assert_eq!(d[1].event.as_deref(), Some("event6"));
    assert_eq!(evdev::find(&d, "02:50:48:41:49:4B", "nothing").unwrap().event.as_deref(), Some("event6"));
    assert_eq!(evdev::find(&d, "00:00:00:00:00:00", "AT Translated").unwrap().event.as_deref(), Some("event0"));
    assert!(evdev::find(&d, "00:00:00:00:00:00", "").is_none());
    // struct input_event: timeval, type 1, code 30, value 1
    let mut b = vec![0u8; evdev::event_size()];
    let t = evdev::event_size() - 8;
    b[t..t + 2].copy_from_slice(&1u16.to_ne_bytes());
    b[t + 2..t + 4].copy_from_slice(&30u16.to_ne_bytes());
    b[t + 4..].copy_from_slice(&1i32.to_ne_bytes());
    assert_eq!(evdev::parse_event(&b), Some(evdev::InputEvent { kind: 1, code: 30, value: 1 }));
    assert!(evdev::parse_event(&b[..10]).is_none());
}

#[test]
fn scenarios_are_read_with_their_variables_and_the_built_in_ones_all_read() {
    assert_eq!(script::words(r#"wait-event "paired hci0 X" 30"#).unwrap(), vec!["wait-event", "paired hci0 X", "30"]);
    assert_eq!(script::words(r#"echo "a \"b\" c""#).unwrap(), vec!["echo", r#"a "b" c"#]);
    assert_eq!(script::words(r#"echo """#).unwrap(), vec!["echo", ""]);
    assert!(script::words(r#"echo "open"#).is_err());
    let mut vars = HashMap::new();
    vars.insert("KB".to_string(), KB.to_string());
    vars.insert("KBX".to_string(), "long".to_string());
    vars.insert("HCI".to_string(), "hci0".to_string());
    vars.insert("MOUSE".to_string(), MOUSE.to_string());
    vars.insert("SIM".to_string(), "S".to_string());
    vars.insert("BT".to_string(), "/root/phai-bluetooth".to_string());
    assert_eq!(script::substitute("pair $KB $KBX $HCI", &vars), format!("pair {KB} long hci0"));
    assert_eq!(script::parse_line("ctl pair X hci0").unwrap(), Some(script::Step::Ctl { request: "pair X hci0".into(), may_fail: false }));
    assert_eq!(script::parse_line("  # comment").unwrap(), None);
    assert!(script::parse_line("sleep forever").is_err());
    assert!(script::parse_line("sleep 99999").is_err());
    assert!(script::parse_line("move 500 0").is_err());
    assert!(script::parse_line("device lamp off").is_err());
    assert!(script::parse_line("fly away").is_err());
    for (name, text) in script::BUILT_IN {
        let steps = script::parse(text, &vars).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!steps.is_empty(), "{name}");
        assert!(text.lines().next().unwrap().starts_with("# "), "{name} begins by saying what it is");
    }
}

// ------------------------------------------------------------------ the speaker

#[test]
fn a_speaker_that_calls_opens_its_own_channels_and_hears_a_tone() {
    use crate::controller::Kind;
    use phai_a2dp::a2dp::{SbcCaps, Source};
    let a = Bdaddr::parse("02:50:48:41:49:53").unwrap();
    let mut c = Controller::new(Bdaddr::parse("02:50:48:41:49:00").unwrap(), 7);
    c.remotes.push(Remote::speaker(a, "Speaker"));
    c.remotes[0].link_key = Some(([9; 16], 4));
    assert!(c.call(Kind::Speaker, 1).is_err(), "nobody listens");
    c.feed(&Packet::Command { opcode: 0x0c1a, params: vec![2] }.encode(), 1);
    c.call(Kind::Speaker, 1).unwrap();
    // what the host says, and every packet to it of one kind
    fn all(c: &mut Controller, t: &mut u64) -> Vec<Packet> {
        *t += 500;
        c.tick(*t);
        std::iter::from_fn(|| c.pop_due(*t)).map(|p| hci::parse(&p).unwrap()).collect()
    }
    let mut t = 1;
    let events = |v: &[Packet]| v.iter().filter_map(|p| if let Packet::Event { code, .. } = p { Some(*code) } else { None }).collect::<Vec<u8>>();
    assert!(events(&all(&mut c, &mut t)).contains(&hci::ev::CONN_REQUEST));
    let mut p = a.0.to_vec();
    p.push(0);
    c.feed(&Packet::Command { opcode: 0x0409, params: p }.encode(), t);
    assert!(events(&all(&mut c, &mut t)).ends_with(&[hci::ev::CONN_COMPLETE, hci::ev::LINK_KEY_REQ]));
    let mut p = a.0.to_vec();
    p.extend_from_slice(&[9; 16]);
    c.feed(&Packet::Command { opcode: 0x040b, params: p }.encode(), t);
    let v = all(&mut c, &mut t);
    assert!(events(&v).contains(&hci::ev::ENCRYPT_CHANGE));
    // its Connection Request: signalling channel, code 2, PSM 0x19, its channel 0x40
    let acl = |v: &[Packet]| v.iter().filter_map(|p| if let Packet::Acl { data, .. } = p { Some(data.clone()) } else { None }).collect::<Vec<_>>();
    assert_eq!(acl(&v), [hex("08 00 01 00 02 01 04 00 19 00 40 00")]);
    let send = |c: &mut Controller, t: u64, cid: u16, b: &[u8]| hci::acl_frames(1, cid, b).into_iter().for_each(|f| c.feed(&f, t));
    // pending, then taken with the host's channel 0x50; then both configured
    send(&mut c, t, 1, &hex("03 01 08 00 00 00 40 00 01 00 02 00"));
    send(&mut c, t, 1, &hex("03 01 08 00 50 00 40 00 00 00 00 00"));
    // its Configuration Request says it takes 895 bytes
    assert_eq!(acl(&all(&mut c, &mut t)), [hex("0c 00 01 00 04 02 08 00 50 00 00 00 01 02 7f 03")]);
    send(&mut c, t, 1, &hex("05 02 06 00 40 00 00 00 00 00"));
    send(&mut c, t, 1, &hex("04 07 04 00 40 00 00 00"));
    let v = acl(&all(&mut c, &mut t));
    // AVDTP Discover (6.: single packet, command; signal 1) on the host's channel
    assert_eq!(v.last().unwrap()[..], [2, 0, 0x50, 0, v.last().unwrap()[4], 1]);
    // one free audio source, end point 1; it can do SBC; both answers by hand
    for (sig, answer) in [(1, "04 00"), (2, "01 00 07 06 00 00 3f 15 02 33"), (3, "")] {
        let l = v.last().unwrap()[4] & 0xf0;
        let mut b = vec![(l & 0xf0).wrapping_add((sig - 1) << 4) | 2, sig];
        b.extend(hex(answer));
        send(&mut c, t, 0x40, &b);
        let next = acl(&all(&mut c, &mut t));
        assert_eq!((next[0][5], next[0][6]), (match sig { 1 => 2, 2 => 3, _ => 6 }, 1 << 2), "{next:02x?}");
    }
    let l = v.last().unwrap()[4].wrapping_add(3 << 4);
    send(&mut c, t, 0x40, &[l | 2, 6]);
    // the second channel
    assert_eq!(acl(&all(&mut c, &mut t))[0][4..], hex("02 03 04 00 19 00 41 00"));
    send(&mut c, t, 1, &hex("03 03 08 00 51 00 41 00 00 00 00 00"));
    send(&mut c, t, 1, &hex("05 04 06 00 41 00 00 00 00 00"));
    send(&mut c, t, 1, &hex("04 08 04 00 41 00 00 00"));
    assert!(c.speaker_ready());
    // sound before Start is a fault, and after it is heard
    let caps = SbcCaps::from_bytes(&[0x11, 0x15, 2, 51]).unwrap().one().unwrap();
    let mut s = Source::new(caps, 895, 1).unwrap();
    let mut n = 0;
    let mut packet = || {
        let pcm: Vec<i16> = (0..s.frames_per_packet() * 128).flat_map(|i| [((n + i) as f64 / 48_000.0 * 1000.0 * std::f64::consts::TAU).sin() * 16_000.0; 2]).map(|v| v as i16).collect();
        n += pcm.len() / 2;
        s.build_packet(&pcm)
    };
    send(&mut c, t, 0x41, &packet());
    send(&mut c, t, 0x40, &[0x00, 7, 5 << 2]);
    assert!(c.speaker.streaming());
    c.speaker.clear();
    for _ in 0..80 {
        send(&mut c, t, 0x41, &packet());
    }
    let h = c.speaker.heard().unwrap();
    assert!(h.seconds > 0.9 && h.gaps == 0 && h.hz.iter().all(|x| (x - 1000.0).abs() < 2.0), "{h:?}");
}
