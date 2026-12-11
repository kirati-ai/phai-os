//! Tests against mgmt-api.txt's layouts, the Core Specification's data formats and Assigned
//! Numbers: every byte vector here is written out by hand from those documents, not made by the
//! encoder it checks.

use crate::addr::Random;
use crate::core::{ASK_TIMEOUT, COMMAND_TIMEOUT, MAX_EVENTS, PAIR_TIMEOUT, RESCAN_DELAY};
use crate::keys::{Irk, LinkKey, LongTermKey, Record, Store};
use crate::mgmt::{decode, ev, op, packet, Command, Event as M, Malformed, Reason, Settings};
use crate::*;
use std::path::PathBuf;

// ---- helpers ----

/// 00:1A:7D:DA:71:13 (a classic device): wire order least significant first.
pub(crate) const DEV: [u8; 6] = [0x13, 0x71, 0xDA, 0x7D, 0x1A, 0x00];
pub(crate) const HCI0: [u8; 6] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
pub(crate) const HCI1: [u8; 6] = [0x11, 0x12, 0x13, 0x14, 0x15, 0x16];

pub(crate) fn dev() -> Address {
    Address(DEV)
}

pub(crate) fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phai-bluetooth-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(crate) fn cc(index: u16, opcode: u16, status: u8, params: &[u8]) -> Vec<u8> {
    let mut p = opcode.to_le_bytes().to_vec();
    p.push(status);
    p.extend_from_slice(params);
    packet(ev::CMD_COMPLETE, index, &p)
}

pub(crate) fn cs(index: u16, opcode: u16, status: u8) -> Vec<u8> {
    let mut p = opcode.to_le_bytes().to_vec();
    p.push(status);
    packet(ev::CMD_STATUS, index, &p)
}

/// Read Controller Information's 280 bytes, field by field as mgmt-api.txt lists them.
pub(crate) fn info(addr: [u8; 6], supported: u32, current: u32, name: &str) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(9); // Bluetooth_Version: 5.0
    p.extend_from_slice(&[0x02, 0x00]); // Manufacturer: Intel
    p.extend_from_slice(&supported.to_le_bytes());
    p.extend_from_slice(&current.to_le_bytes());
    p.extend_from_slice(&[0x0c, 0x01, 0x00]); // Class_Of_Device: computer, laptop
    let mut n = name.as_bytes().to_vec();
    n.resize(249, 0);
    p.extend_from_slice(&n);
    p.extend_from_slice(&[0u8; 11]);
    assert_eq!(p.len(), 280);
    p
}

/// What a dual-mode adapter supports: powered, connectable, fast, discoverable, bondable, link
/// security, SSP, BR/EDR, LE, advertising, secure connections, privacy...
pub(crate) const ALL: u32 = 0x0000_3eff;
/// What it has on: BR/EDR and LE only (powered off).
pub(crate) const OFF: u32 = Settings::BREDR | Settings::LE;
pub(crate) const ON: u32 = OFF | Settings::POWERED | Settings::CONNECTABLE | Settings::BONDABLE | Settings::SSP;

pub(crate) fn outs(c: &mut Core) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| c.pop_out()).collect()
}

pub(crate) fn opcodes(o: &[Vec<u8>]) -> Vec<u16> {
    o.iter().map(|p| u16::from_le_bytes([p[0], p[1]])).collect()
}

/// A core with adapter 0 read (settings `current`), its first commands taken.
pub(crate) fn ready(opts: Options, current: u32) -> Core {
    let mut c = Core::new(opts, 0);
    outs(&mut c);
    c.feed(&cc(0xffff, op::READ_VERSION, 0, &[1, 22, 0]), 1);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[1, 0, 0, 0]), 1);
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, current, "phai")), 2);
    // answer the setup so nothing is left pending
    for p in outs(&mut c) {
        let o = u16::from_le_bytes([p[0], p[1]]);
        let ret: Vec<u8> = match o {
            op::GET_CONNECTIONS => vec![0, 0],
            op::LOAD_LINK_KEYS | op::LOAD_LONG_TERM_KEYS | op::LOAD_IRKS | op::SET_IO_CAPABILITY => vec![],
            _ => current.to_le_bytes().to_vec(),
        };
        c.feed(&cc(0, o, 0, &ret), 3);
    }
    c.take_events();
    c
}

/// Device Found, laid out as mgmt-api.txt says: address, type, RSSI, flags, EIR length, EIR.
pub(crate) fn found(index: u16, addr: [u8; 6], t: u8, rssi: i8, flags: u32, eir: &[u8]) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(t);
    p.push(rssi as u8);
    p.extend_from_slice(&flags.to_le_bytes());
    p.extend_from_slice(&(eir.len() as u16).to_le_bytes());
    p.extend_from_slice(eir);
    packet(ev::DEVICE_FOUND, index, &p)
}

pub(crate) fn addr_ev(code: u16, index: u16, addr: [u8; 6], t: u8, rest: &[u8]) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(t);
    p.extend_from_slice(rest);
    packet(code, index, &p)
}

pub(crate) fn link_key_ev(store: u8, addr: [u8; 6]) -> Vec<u8> {
    let mut p = vec![store];
    p.extend_from_slice(&addr);
    p.extend_from_slice(&[0x00, 0x05]); // BR/EDR, authenticated combination from P-192
    p.extend_from_slice(&[0xAA; 16]);
    p.push(0);
    packet(ev::NEW_LINK_KEY, 0, &p)
}

// ---- addresses ----

#[test]
fn addresses_read_and_written_most_significant_first() {
    let a = Address::parse("00:1a:7D:DA:71:13").unwrap();
    assert_eq!(a.0, DEV, "on the wire least significant first");
    assert_eq!(a.to_string(), "00:1A:7D:DA:71:13");
    assert_eq!(a.file_name(), "00-1A-7D-DA-71-13");
    assert_eq!(Address::parse(&a.file_name()), Some(a));
    for bad in ["", "00:1A:7D:DA:71", "00:1A:7D:DA:71:13:00", "0:1A:7D:DA:71:13", "GG:1A:7D:DA:71:13", "001A7DDA7113"] {
        assert_eq!(Address::parse(bad), None, "{bad}");
    }
    assert_eq!(Address::parse("C0:00:00:00:00:01").unwrap().random(), Random::Static);
    assert_eq!(Address::parse("4A:00:00:00:00:01").unwrap().random(), Random::Resolvable);
    assert_eq!(Address::parse("0A:00:00:00:00:01").unwrap().random(), Random::NonResolvable);
    assert_eq!(AddressType::LeRandom.bit(), 0x04);
    assert_eq!(AddressType::from_word("le-public"), Some(AddressType::LePublic));
}

// ---- commands, byte for byte ----

#[test]
fn commands_laid_out_as_mgmt_api_says() {
    let a = dev();
    let cases: Vec<(Command, u16, Vec<u8>)> = vec![
        (Command::ReadVersion, 0xffff, vec![0x01, 0x00, 0xff, 0xff, 0x00, 0x00]),
        (Command::ReadIndexList, 0xffff, vec![0x03, 0x00, 0xff, 0xff, 0x00, 0x00]),
        (Command::ReadInfo, 1, vec![0x04, 0x00, 0x01, 0x00, 0x00, 0x00]),
        (Command::SetPowered(true), 0, vec![0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]),
        (Command::SetDiscoverable(Discoverable::General, 180), 0, vec![0x06, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0xb4, 0x00]),
        (Command::SetConnectable(false), 0, vec![0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]),
        (Command::SetBondable(true), 0, vec![0x09, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]),
        (Command::SetSsp(true), 0, vec![0x0b, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]),
        (Command::SetLe(true), 0, vec![0x0d, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]),
        (Command::SetClass { major: 0x01, minor: 0x0c }, 0, vec![0x0e, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x0c]),
        (Command::Disconnect(a, AddressType::BrEdr), 0, vec![0x14, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]),
        (Command::GetConnections, 0, vec![0x15, 0x00, 0x00, 0x00, 0x00, 0x00]),
        (Command::SetIoCapability(IoCapability::KeyboardDisplay), 0, vec![0x18, 0x00, 0x00, 0x00, 0x01, 0x00, 0x04]),
        (Command::PairDevice(a, AddressType::BrEdr, IoCapability::KeyboardDisplay), 0, vec![0x19, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x04]),
        (Command::CancelPairDevice(a, AddressType::BrEdr), 0, vec![0x1a, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]),
        (Command::UnpairDevice(a, AddressType::LePublic, true), 0, vec![0x1b, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01, 0x01]),
        (Command::UserConfirmReply(a, AddressType::BrEdr), 0, vec![0x1c, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]),
        (Command::UserConfirmNegReply(a, AddressType::BrEdr), 0, vec![0x1d, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]),
        // passkey 123456 = 0x0001e240
        (Command::UserPasskeyReply(a, AddressType::LeRandom, 123456), 0, vec![0x1e, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x02, 0x40, 0xe2, 0x01, 0x00]),
        (Command::UserPasskeyNegReply(a, AddressType::BrEdr), 0, vec![0x1f, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]),
        (Command::StartDiscovery(0x07), 0, vec![0x23, 0x00, 0x00, 0x00, 0x01, 0x00, 0x07]),
        (Command::StopDiscovery(0x06), 1, vec![0x24, 0x00, 0x01, 0x00, 0x01, 0x00, 0x06]),
        (Command::ConfirmName(a, AddressType::BrEdr, false), 0, vec![0x25, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x00]),
        (Command::SetSecureConn(1), 0, vec![0x2d, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]),
        (Command::AddDevice(a, AddressType::LePublic, 2), 0, vec![0x33, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01, 0x02]),
    ];
    for (c, index, want) in cases {
        assert_eq!(c.encode(index), want, "{c:?}");
    }
    // PIN Code Reply: address, type, PIN_Length, PIN_Code[16]
    let p = Command::PinCodeReply(a, AddressType::BrEdr, b"0000".to_vec()).encode(0);
    let mut want = vec![0x16, 0x00, 0x00, 0x00, 0x18, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x04, b'0', b'0', b'0', b'0'];
    want.resize(6 + 24, 0);
    assert_eq!(p, want);
}

#[test]
fn local_name_fits_its_fields_and_cuts_thai_at_a_letter() {
    let p = Command::SetLocalName { name: "เครื่องของรุ่ง".into(), short: "Phai".into() }.encode(0);
    assert_eq!(&p[..6], &[0x0f, 0x00, 0x00, 0x00, 0x04, 0x01], "260 bytes of parameters");
    assert_eq!(p.len(), 6 + 260);
    let n = "เครื่องของรุ่ง".len();
    assert_eq!(&p[6..6 + n], "เครื่องของรุ่ง".as_bytes());
    assert!(p[6 + n..6 + 249].iter().all(|&b| b == 0));
    assert_eq!(&p[6 + 249..6 + 253], b"Phai");
    // 100 Thai letters are 300 bytes: cut to 246 (82 letters), never inside one; the NUL kept
    let long = "ก".repeat(100);
    let p = Command::SetLocalName { name: long, short: String::new() }.encode(0);
    assert_eq!(&p[6..6 + 246], "ก".repeat(82).as_bytes());
    assert!(p[6 + 246..6 + 249].iter().all(|&b| b == 0));
    assert_eq!(p.len(), 6 + 260);
}

#[test]
fn key_loads_laid_out_as_mgmt_api_says() {
    let lk = LinkKey { address: dev(), address_type: AddressType::BrEdr, key_type: 0x05, value: [0xAA; 16], pin_len: 0 };
    let p = Command::LoadLinkKeys { debug: false, keys: vec![lk] }.encode(0);
    let mut want = vec![0x12, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x01, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x05];
    want.extend_from_slice(&[0xAA; 16]);
    want.push(0);
    assert_eq!(p, want);

    let ltk = LongTermKey { address: dev(), address_type: AddressType::LePublic, key_type: 0x03, initiator: 0, enc_size: 16, ediv: 0x1234, rand: [1, 2, 3, 4, 5, 6, 7, 8], value: [0xBB; 16] };
    let p = Command::LoadLongTermKeys(vec![ltk]).encode(0);
    let mut want = vec![0x13, 0x00, 0x00, 0x00, 0x26, 0x00, 0x01, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01, 0x03, 0x00, 0x10, 0x34, 0x12, 1, 2, 3, 4, 5, 6, 7, 8];
    want.extend_from_slice(&[0xBB; 16]);
    assert_eq!(p, want);
    assert_eq!(LongTermKey::decode(&p[8..]), Some(ltk));

    let irk = Irk { address: dev(), address_type: AddressType::LePublic, value: [0xCC; 16] };
    let p = Command::LoadIrks(vec![irk]).encode(0);
    let mut want = vec![0x30, 0x00, 0x00, 0x00, 0x19, 0x00, 0x01, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01];
    want.extend_from_slice(&[0xCC; 16]);
    assert_eq!(p, want);
    // none: only the count
    assert_eq!(Command::LoadLinkKeys { debug: false, keys: vec![] }.encode(0), vec![0x12, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00]);
}

#[test]
fn keys_the_kernel_would_refuse_are_known() {
    let lk = |t, k| LinkKey { address: dev(), address_type: t, key_type: k, value: [0; 16], pin_len: 0 };
    assert!(lk(AddressType::BrEdr, 0x08).valid());
    assert!(!lk(AddressType::BrEdr, 0x09).valid(), "unknown type");
    assert!(!lk(AddressType::BrEdr, 0x03).valid(), "debug key");
    assert!(!lk(AddressType::LePublic, 0x04).valid(), "a link key is classic");
    let ltk = |a: &str, t, ini, size| LongTermKey { address: Address::parse(a).unwrap(), address_type: t, key_type: 1, initiator: ini, enc_size: size, ediv: 0, rand: [0; 8], value: [0; 16] };
    assert!(ltk("00:1A:7D:DA:71:13", AddressType::LePublic, 1, 16).valid());
    assert!(ltk("C1:00:00:00:00:01", AddressType::LeRandom, 0, 7).valid(), "static random");
    assert!(!ltk("41:00:00:00:00:01", AddressType::LeRandom, 0, 16).valid(), "a private address is no identity");
    assert!(!ltk("00:1A:7D:DA:71:13", AddressType::BrEdr, 0, 16).valid());
    assert!(!ltk("00:1A:7D:DA:71:13", AddressType::LePublic, 2, 16).valid(), "initiator 0 or 1");
    assert!(!ltk("00:1A:7D:DA:71:13", AddressType::LePublic, 0, 6).valid(), "7 to 16 bytes");
    assert!(Irk { address: Address::parse("C1:00:00:00:00:01").unwrap(), address_type: AddressType::LeRandom, value: [0; 16] }.valid());
    assert!(!Irk { address: Address::parse("41:00:00:00:00:01").unwrap(), address_type: AddressType::LeRandom, value: [0; 16] }.valid());
}

// ---- events, byte for byte ----

#[test]
fn events_read_as_mgmt_api_lays_them_out() {
    // Device Found: 00:1A:7D:DA:71:13 LE public, -60 dBm, confirm name, EIR "Mouse"
    let b = [0x12, 0x00, 0x00, 0x00, 0x15, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01, 0xc4, 0x01, 0x00, 0x00, 0x00, 0x07, 0x00, 0x06, 0x09, b'M', b'o', b'u', b's', b'e'];
    assert_eq!(decode(&b), Ok((0, M::DeviceFound { address: dev(), kind: AddressType::LePublic, rssi: -60, flags: 1, eir: vec![0x06, 0x09, b'M', b'o', b'u', b's', b'e'] })));
    // Device Connected: no RSSI byte
    let b = [0x0b, 0x00, 0x01, 0x00, 0x0d, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(decode(&b), Ok((1, M::DeviceConnected { address: dev(), kind: AddressType::BrEdr, flags: 8, eir: vec![] })));
    // Device Disconnected with its reason, and without (a kernel before 3.5)
    let b = [0x0c, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x03];
    assert_eq!(decode(&b), Ok((0, M::DeviceDisconnected { address: dev(), kind: AddressType::BrEdr, reason: 3 })));
    let b = [0x0c, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00];
    assert_eq!(decode(&b), Ok((0, M::DeviceDisconnected { address: dev(), kind: AddressType::BrEdr, reason: 0 })));
    // User Confirmation Request: hint 0, value 123456
    let b = [0x0f, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x00, 0x40, 0xe2, 0x01, 0x00];
    assert_eq!(decode(&b), Ok((0, M::UserConfirmRequest { address: dev(), kind: AddressType::BrEdr, hint: false, value: 123456 })));
    // Passkey Notify: 000042, 3 entered
    let b = [0x17, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x02, 0x2a, 0x00, 0x00, 0x00, 0x03];
    assert_eq!(decode(&b), Ok((0, M::PasskeyNotify { address: dev(), kind: AddressType::LeRandom, passkey: 42, entered: 3 })));
    // PIN Code Request, secure
    let b = [0x0e, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x01];
    assert_eq!(decode(&b), Ok((0, M::PinCodeRequest { address: dev(), kind: AddressType::BrEdr, secure: true })));
    // Authentication Failed: status 0x05
    let b = [0x11, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x05];
    assert_eq!(decode(&b), Ok((0, M::AuthFailed { address: dev(), kind: AddressType::BrEdr, status: Status::AUTH_FAILED })));
    // New Link Key: store, then the 25-byte key
    let b = link_key_ev(1, DEV);
    assert_eq!(&b[..6], &[0x09, 0x00, 0x00, 0x00, 0x1a, 0x00]);
    assert_eq!(decode(&b), Ok((0, M::NewLinkKey { store: true, key: LinkKey { address: dev(), address_type: AddressType::BrEdr, key_type: 5, value: [0xAA; 16], pin_len: 0 } })));
    // New Identity Resolving Key: store, random address, then the key with its identity
    let mut b = vec![0x18, 0x00, 0x00, 0x00, 0x1e, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x4a];
    b.extend_from_slice(&[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x01]);
    b.extend_from_slice(&[0xCC; 16]);
    assert_eq!(
        decode(&b),
        Ok((0, M::NewIrk { store: true, random: Address::parse("4A:00:00:00:00:01").unwrap(), key: Irk { address: dev(), address_type: AddressType::LePublic, value: [0xCC; 16] } }))
    );
    // Discovering, New Settings, Index Added/Removed, Command Complete/Status
    assert_eq!(decode(&[0x13, 0x00, 0x00, 0x00, 0x02, 0x00, 0x07, 0x01]), Ok((0, M::Discovering { kinds: 7, on: true })));
    assert_eq!(decode(&[0x06, 0x00, 0x00, 0x00, 0x04, 0x00, 0x81, 0x00, 0x00, 0x00]), Ok((0, M::NewSettings(Settings(0x81)))));
    assert_eq!(decode(&[0x04, 0x00, 0x02, 0x00, 0x00, 0x00]), Ok((2, M::IndexAdded)));
    assert_eq!(decode(&[0x05, 0x00, 0x02, 0x00, 0x00, 0x00]), Ok((2, M::IndexRemoved)));
    assert_eq!(
        decode(&[0x01, 0x00, 0x00, 0x00, 0x07, 0x00, 0x05, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]),
        Ok((0, M::CommandComplete { opcode: op::SET_POWERED, status: Status::SUCCESS, params: vec![1, 0, 0, 0] }))
    );
    assert_eq!(decode(&[0x02, 0x00, 0x00, 0x00, 0x03, 0x00, 0x05, 0x00, 0x12]), Ok((0, M::CommandStatus { opcode: op::SET_POWERED, status: Status::RFKILLED })));
    // a later kernel's event: passed over by code
    assert_eq!(decode(&[0x2f, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]), Ok((0, M::Other(0x2f))));
}

#[test]
fn broken_packets_are_refused_not_trusted() {
    assert_eq!(decode(&[0x01, 0x00, 0x00]), Err(Malformed("shorter than a header")));
    // the header says 4, the packet has 3
    assert_eq!(decode(&[0x06, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00]), Err(Malformed("length is not the packet's")));
    assert!(decode(&[0x06, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00]).is_err(), "settings are 4 bytes");
    // an EIR length past the packet's end
    let mut b = found(0, DEV, 0, -50, 0, &[2, 1, 6]);
    b[18] = 0x40;
    assert!(decode(&b).is_err());
    // an address type the document does not have
    assert!(decode(&addr_ev(ev::DEVICE_UNPAIRED, 0, DEV, 7, &[])).is_err());
    // every cut of a good packet is refused or read, never a panic
    let good = found(0, DEV, 1, -50, 1, &[6, 9, b'M', b'o', b'u', b's', b'e']);
    for n in 0..good.len() {
        let mut b = good[..n].to_vec();
        if b.len() >= 6 {
            let l = (b.len() - 6) as u16;
            b[4..6].copy_from_slice(&l.to_le_bytes());
        }
        let _ = decode(&b);
    }
}

#[test]
fn answers_read_as_mgmt_api_lays_them_out() {
    let i = mgmt::read_info(&info(HCI0, ALL, ON, "phai")).unwrap();
    assert_eq!(i.address.to_string(), "06:05:04:03:02:01");
    assert_eq!((i.version, i.manufacturer, i.class), (9, 2, 0x00010c));
    assert_eq!((i.supported, i.current, i.name.as_str(), i.short_name.as_str()), (Settings(ALL), Settings(ON), "phai", ""));
    assert_eq!(mgmt::read_info(&info(HCI0, ALL, ON, "phai")[..279]), None);
    assert_eq!(mgmt::read_index_list(&[2, 0, 0, 0, 1, 0]), vec![0, 1]);
    assert_eq!(mgmt::read_index_list(&[5, 0, 0, 0]), vec![0], "a count past the data");
    assert_eq!(mgmt::read_index_list(&[]), Vec::<u16>::new());
    let mut c = vec![2, 0];
    c.extend_from_slice(&DEV);
    c.push(0);
    c.extend_from_slice(&HCI1);
    c.push(2);
    assert_eq!(mgmt::read_connections(&c), vec![(dev(), AddressType::BrEdr), (Address(HCI1), AddressType::LeRandom)]);
    assert_eq!(mgmt::read_version(&[1, 22, 0]), Some((1, 22)));
    assert_eq!(mgmt::version_name(9), "5.0");
    assert_eq!(Settings(Settings::POWERED | Settings::LE | 1 << 30).names(), ["powered", "le", "bit30"]);
}

#[test]
fn every_status_code_has_words_and_a_thai_sentence() {
    let mut en = std::collections::HashSet::new();
    let mut th = std::collections::HashSet::new();
    for c in 0..=0x14u8 {
        let s = Status(c);
        assert!(en.insert(s.english()), "{c}");
        assert!(th.insert(s.thai()), "{c}");
        assert!(s.thai().chars().any(|ch| ('\u{0E00}'..='\u{0E7F}').contains(&ch)), "{c}: Thai");
    }
    assert_eq!(Status(0x99).english(), "Unknown Error");
    assert!(Status(0x99).thai().contains("153"));
    assert_eq!(Status::RFKILLED.thai(), "บลูทูธถูกปิดด้วยสวิตช์หรือโหมดเครื่องบิน");
    assert_eq!(Reason(3).english(), "disconnected by the device");
}

// ---- what devices say of themselves ----

#[test]
fn eir_and_advertising_data_read() {
    let mut d = vec![];
    d.extend_from_slice(&[2, 0x01, 0x06]); // flags
    d.extend_from_slice(&[5, 0x03, 0x0B, 0x11, 0x0E, 0x11]); // 16-bit UUIDs: audio sink, AV remote
    d.extend_from_slice(&[4, 0x0D, 0x14, 0x04, 0x24]); // class 0x240414
    d.extend_from_slice(&[3, 0x19, 0x41, 0x08]); // appearance 0x0841
    d.extend_from_slice(&[2, 0x0A, 0xF4]); // TX power -12
    let name = "ลำโพงไผ่";
    d.push(1 + name.len() as u8);
    d.push(0x09);
    d.extend_from_slice(name.as_bytes());
    // a 128-bit UUID on the base (0x180F, battery) and one not on it
    d.extend_from_slice(&[17, 0x07, 0xFB, 0x34, 0x9B, 0x5F, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00, 0x0F, 0x18, 0x00, 0x00]);
    d.extend_from_slice(&[17, 0x07, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
    d.extend_from_slice(&[5, 0x05, 0x12, 0x18, 0x00, 0x00]); // 32-bit 0x00001812 (HID)
    d.extend_from_slice(&[4, 0xFF, 0x4C, 0x00, 0x02]); // manufacturer 0x004C
    let e = eir::parse(&d);
    assert_eq!(e.flags, Some(6));
    assert_eq!(e.uuids, vec![0x110B, 0x110E, 0x180F, 0x1812]);
    assert_eq!(e.class, Some(0x240414));
    assert_eq!(e.appearance, Some(0x0841));
    assert_eq!(e.tx_power, Some(-12));
    assert_eq!(e.name.as_deref(), Some(name));
    assert_eq!(e.manufacturer, Some(0x004C));
    // a zero length ends it; a structure cut off by the end is left out
    let e = eir::parse(&[2, 0x01, 0x06, 0, 3, 0x19, 0xc1, 0x03]);
    assert_eq!((e.flags, e.appearance), (Some(6), None));
    let e = eir::parse(&[2, 0x01, 0x06, 9, 0x09, b'a', b'b']);
    assert_eq!((e.flags, e.name), (Some(6), None));
    // a shortened name; a name padded with NULs and carrying a control character; an empty one
    assert_eq!(eir::parse(&[4, 0x08, b'P', b'h', b'a']).short_name.as_deref(), Some("Pha"));
    assert_eq!(eir::parse(&[7, 0x09, b'K', b'\n', b'b', b'd', 0, 0]).name.as_deref(), Some("Kbd"));
    assert_eq!(eir::parse(&[3, 0x09, b' ', 0]).name, None);
    // invalid UTF-8 shows as U+FFFD, not dropped
    assert_eq!(eir::parse(&[3, 0x09, 0xff, b'x']).name.as_deref(), Some("\u{FFFD}x"));
    assert_eq!(eir::parse(&[]), eir::Eir::default());
}

#[test]
fn kinds_from_class_of_device() {
    use kind::from_class;
    let cases = [
        (0x240404, Some(Kind::Headphones)), // audio/video, wearable headset
        (0x240418, Some(Kind::Headphones)), // headphones
        (0x240408, Some(Kind::Headphones)), // hands-free
        (0x240414, Some(Kind::Speaker)),    // loudspeaker
        (0x240420, Some(Kind::Car)),        // car audio
        (0x002580, Some(Kind::Mouse)),      // peripheral, pointing device
        (0x002540, Some(Kind::Keyboard)),   // peripheral, keyboard
        (0x0025c0, Some(Kind::Keyboard)),   // combo keyboard and pointing
        (0x002508, Some(Kind::GameController)),
        (0x002504, Some(Kind::GameController)), // joystick
        (0x002594, Some(Kind::Pen)),            // pointing, digitizer tablet
        (0x5a020c, Some(Kind::Phone)),          // smartphone
        (0x00010c, Some(Kind::Computer)),       // laptop
        (0x000104, Some(Kind::Computer)),       // desktop
        (0x00011c, Some(Kind::Tablet)),
        (0x040680, Some(Kind::Printer)),
        (0x000620, Some(Kind::Camera)),
        (0x000704, Some(Kind::Watch)),
        (0x000814, Some(Kind::GameController)), // toy, game
        (0x000000, None),
        (0x001f00, None), // uncategorized
        (0x002500, None), // peripheral, nothing said
    ];
    for (c, k) in cases {
        assert_eq!(from_class(c), k, "0x{c:06x}");
    }
}

#[test]
fn kinds_from_appearance_and_services() {
    use kind::{from_appearance, kind};
    let cases = [
        (0x03c1, Some(Kind::Keyboard)),
        (0x03c2, Some(Kind::Mouse)),
        (0x03c9, Some(Kind::Mouse)), // touchpad
        (0x03c3, Some(Kind::GameController)),
        (0x03c4, Some(Kind::GameController)),
        (0x03c7, Some(Kind::Pen)),
        (0x0941, Some(Kind::Headphones)), // earbud
        (0x0943, Some(Kind::Headphones)),
        (0x0a40, Some(Kind::Headphones)), // hearing aid
        (0x0841, Some(Kind::Speaker)),
        (0x0040, Some(Kind::Phone)),
        (0x0080, Some(Kind::Computer)),
        (0x0083, Some(Kind::Computer)), // laptop
        (0x0087, Some(Kind::Tablet)),
        (0x00c1, Some(Kind::Watch)),
        (0x0a81, Some(Kind::GameController)),
        (0x0000, None),
        (0x03c0, None), // generic HID
        (0x0340, None), // heart rate sensor
    ];
    for (a, k) in cases {
        assert_eq!(from_appearance(a), k, "0x{a:04x}");
    }
    assert_eq!(kind(Some(0x002580), Some(0x03c1), &[]), Kind::Keyboard, "appearance first");
    assert_eq!(kind(Some(0x002580), Some(0x0000), &[]), Kind::Mouse, "then the class");
    assert_eq!(kind(None, None, &[0x110B]), Kind::Speaker, "then the services");
    assert_eq!(kind(None, None, &[0x110B, 0x111F]), Kind::Phone, "a hands-free gateway is a phone");
    assert_eq!(kind(None, None, &[]), Kind::Other);
    assert_eq!(Kind::Headphones.group(), Group::Audio);
    assert_eq!(Kind::Pen.group(), Group::Input);
    for k in Kind::ALL {
        assert!(!k.english().is_empty() && !k.thai().is_empty());
    }
}

// ---- the store ----

#[test]
fn records_written_and_read_back() {
    let mut r = Record::new(dev());
    r.name = Some("หูฟัง\nของรุ่ง".into());
    r.class = Some(0x240404);
    r.appearance = Some(0x0941);
    r.link_key = Some(LinkKey { address: dev(), address_type: AddressType::BrEdr, key_type: 8, value: [7; 16], pin_len: 0 });
    let k = LongTermKey { address: dev(), address_type: AddressType::LePublic, key_type: 3, initiator: 0, enc_size: 16, ediv: 0, rand: [0; 8], value: [9; 16] };
    r.put_ltk(k);
    r.put_ltk(LongTermKey { value: [8; 16], ..k });
    assert_eq!(r.ltks.len(), 1, "one per side and type");
    r.put_ltk(LongTermKey { initiator: 1, ..k });
    r.irk = Some(Irk { address: dev(), address_type: AddressType::LePublic, value: [5; 16] });
    let text = r.to_text();
    assert!(text.contains("name = หูฟังของรุ่ง\n"), "one line: {text}");
    assert!(text.contains("link_key = bredr 8 07070707070707070707070707070707 0\n"));
    let back = Record::from_text(dev(), &text);
    assert_eq!(back.name.as_deref(), Some("หูฟังของรุ่ง"));
    assert_eq!((back.class, back.appearance, back.link_key, back.irk), (r.class, r.appearance, r.link_key, r.irk));
    assert_eq!(back.ltks, r.ltks);
    assert_eq!(back.transports(), vec![AddressType::BrEdr, AddressType::LePublic]);
    // a spoiled line costs only itself
    let spoiled = text.replace("link_key = bredr 8 0707", "link_key = bredr 8 07zz");
    let b = Record::from_text(dev(), &spoiled);
    assert_eq!((b.link_key, b.ltks.len(), b.irk.is_some()), (None, 2, true));
}

#[test]
fn the_store_keeps_files_private_and_ignores_strangers() {
    let root = temp("store");
    let st = Store::new(&root);
    let adapter = Address(HCI0);
    let mut r = Record::new(dev());
    r.link_key = Some(LinkKey { address: dev(), address_type: AddressType::BrEdr, key_type: 4, value: [1; 16], pin_len: 0 });
    st.save(adapter, &r).unwrap();
    let dir = root.join("06-05-04-03-02-01");
    assert!(dir.join("00-1A-7D-DA-71-13").is_file());
    std::fs::write(dir.join("notes.txt"), "not a device").unwrap();
    std::fs::write(dir.join("AA-BB-CC-DD-EE-FF"), "name = no keys\n").unwrap();
    let all = st.load(adapter);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].link_key, r.link_key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("00-1A-7D-DA-71-13")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
    st.remove(adapter, dev()).unwrap();
    st.remove(adapter, dev()).unwrap();
    assert!(st.load(adapter).is_empty());
    assert!(st.load(Address(HCI1)).is_empty(), "an adapter never seen");
    let _ = std::fs::remove_dir_all(&root);
}

// ---- rfkill ----

fn switch(sys: &std::path::Path, id: &str, kind: &str, name: &str, soft: u8, hard: u8) {
    let d = sys.join("class/rfkill").join(id);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
    std::fs::write(d.join("name"), format!("{name}\n")).unwrap();
    std::fs::write(d.join("soft"), format!("{soft}\n")).unwrap();
    std::fs::write(d.join("hard"), format!("{hard}\n")).unwrap();
}

#[test]
fn rfkill_said_plainly_and_unblocked() {
    let sys = temp("rfkill");
    switch(&sys, "rfkill0", "bluetooth", "hci0", 1, 0);
    switch(&sys, "rfkill1", "wlan", "phy0", 1, 0);
    switch(&sys, "rfkill2", "bluetooth", "tpacpi_bluetooth_sw", 0, 0);
    switch(&sys, "rfkill10", "bluetooth", "hci1", 0, 1);
    let all = rfkill::read(&sys);
    assert_eq!(all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["rfkill0", "rfkill2", "rfkill10"], "Bluetooth only, by number");
    let a0 = rfkill::for_adapter(&all, 0);
    assert_eq!(a0.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["rfkill0", "rfkill2"], "its own and the machine's");
    assert_eq!(rfkill::state(&a0), Blocked::Soft);
    assert_eq!(rfkill::state(&rfkill::for_adapter(&all, 1)), Blocked::Hard);
    assert_eq!(rfkill::unblock(&sys, None, &a0).unwrap(), 1);
    assert_eq!(std::fs::read_to_string(sys.join("class/rfkill/rfkill0/soft")).unwrap(), "0");
    assert_eq!(std::fs::read_to_string(sys.join("class/rfkill/rfkill1/soft")).unwrap(), "1\n", "Wi-Fi untouched");
    assert_eq!(rfkill::state(&rfkill::for_adapter(&rfkill::read(&sys), 0)), Blocked::No);
    // an older kernel's `state` only: 2 hard-blocked
    let d = sys.join("class/rfkill/rfkill3");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("type"), "bluetooth").unwrap();
    std::fs::write(d.join("name"), "hp-bluetooth").unwrap();
    std::fs::write(d.join("state"), "2").unwrap();
    assert_eq!(rfkill::state(&rfkill::for_adapter(&rfkill::read(&sys), 0)), Blocked::Hard);
    // struct rfkill_event: idx 0, type bluetooth (2), op CHANGE_ALL (3), soft, hard
    assert_eq!(rfkill::change_all_event(false), [0, 0, 0, 0, 2, 3, 0, 0]);
    assert!(rfkill::read(&sys.join("nowhere")).is_empty());
    assert!(Blocked::Hard.thai().contains("สวิตช์"));
    let _ = std::fs::remove_dir_all(&sys);
}

// ---- the core: adapters ----

#[test]
fn start_asks_for_version_and_adapters_then_each_ones_information() {
    let mut c = Core::new(Options::quiet(), 0);
    assert_eq!(outs(&mut c), vec![vec![0x01, 0x00, 0xff, 0xff, 0x00, 0x00], vec![0x03, 0x00, 0xff, 0xff, 0x00, 0x00]]);
    assert!(c.busy());
    c.feed(&cc(0xffff, op::READ_VERSION, 0, &[1, 22, 0]), 1);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[2, 0, 0, 0, 1, 0]), 1);
    assert_eq!(outs(&mut c), vec![vec![0x04, 0x00, 0x00, 0x00, 0x00, 0x00], vec![0x04, 0x00, 0x01, 0x00, 0x00, 0x00]]);
    assert!(c.busy());
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, OFF, "first")), 2);
    // adapter 0 made ready: IO capability, SSP, LE is on already, Secure Connections, bondable,
    // connectable; then its connections
    assert_eq!(opcodes(&outs(&mut c)), [op::SET_IO_CAPABILITY, op::SET_SSP, op::SET_SECURE_CONN, op::SET_BONDABLE, op::SET_CONNECTABLE, op::GET_CONNECTIONS]);
    c.feed(&cc(1, op::READ_INFO, 0, &info(HCI1, ALL, ON | Settings::SECURE_CONN, "second")), 2);
    assert_eq!(opcodes(&outs(&mut c)), [op::SET_IO_CAPABILITY, op::GET_CONNECTIONS]);
    assert!(!c.busy());
    assert_eq!(c.take_events(), vec![Event::AdapterAdded(0), Event::AdapterAdded(1)]);
    assert_eq!(c.mgmt_version(), Some((1, 22)));
    assert_eq!(c.adapters().len(), 2);
    assert_eq!(c.default_adapter(), Some(1), "the powered one");
    let a = c.adapter(0).unwrap();
    assert_eq!((a.name.as_str(), a.address.to_string(), a.version_name(), a.powered()), ("first", "06:05:04:03:02:01".into(), "5.0", false));
    // the bring-up's answers: settings follow
    c.feed(&cc(0, op::SET_SSP, 0, &(OFF | Settings::SSP).to_le_bytes()), 3);
    assert!(c.adapter(0).unwrap().settings.has(Settings::SSP));
    assert_eq!(c.take_events(), vec![Event::AdapterChanged(0)]);
    // a bring-up the controller cannot do is not news
    c.feed(&cs(0, op::SET_SECURE_CONN, 0x0c), 3);
    assert!(c.take_events().is_empty());
}

#[test]
fn no_adapter_at_all() {
    let mut c = Core::new(Options::quiet(), 0);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[0, 0]), 1);
    assert!(!c.busy());
    assert!(c.adapters().is_empty());
    assert_eq!(c.default_adapter(), None);
    assert!(matches!(c.scan(0, true, 2), Err(Error::NoAdapter(0))));
    assert!(matches!(c.power(0, true, 2), Err(Error::NoAdapter(0))));
    assert!(c.devices(0).is_empty());
    // the list refused (no rights, an old kernel): said, and not waited for
    let mut c = Core::new(Options::quiet(), 0);
    c.feed(&cs(0xffff, op::READ_INDEX_LIST, 0x14), 1);
    assert!(!c.busy());
    assert_eq!(c.take_events(), vec![Event::Failed(0xffff, Action::Setup, Status::PERMISSION_DENIED)]);
    // nothing answered at all: not waited for past the command timeout either
    let mut c = Core::new(Options::quiet(), 0);
    c.tick(COMMAND_TIMEOUT + 1);
    assert!(!c.busy());
}

#[test]
fn an_adapter_plugged_in_later_and_unplugged_mid_scan() {
    let mut c = ready(Options::quiet(), ON);
    c.scan(0, true, 10).unwrap();
    c.feed(&cc(0, op::START_DISCOVERY, 0, &[7]), 11);
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 12);
    assert_eq!(c.devices(0).len(), 1);
    c.take_events();
    outs(&mut c);
    c.feed(&packet(ev::INDEX_REMOVED, 0, &[]), 13);
    assert_eq!(c.take_events(), vec![Event::AdapterRemoved(0)]);
    assert!(c.adapters().is_empty() && c.devices(0).is_empty());
    // what was on its way for it is no news and breaks nothing
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 14);
    c.feed(&cc(0, op::STOP_DISCOVERY, 0, &[7]), 14);
    c.feed(&packet(ev::DISCOVERING, 0, &[7, 0]), 14);
    c.tick(10 * PAIR_TIMEOUT);
    assert!(c.take_events().is_empty());
    assert!(outs(&mut c).is_empty(), "no rescan for a gone adapter");
    assert!(matches!(c.scan(0, true, 15), Err(Error::NoAdapter(0))));
    // plugged in again
    c.feed(&packet(ev::INDEX_ADDED, 0, &[]), 16);
    c.feed(&packet(ev::INDEX_ADDED, 0, &[]), 16);
    assert_eq!(outs(&mut c), vec![vec![0x04, 0x00, 0x00, 0x00, 0x00, 0x00]], "asked once");
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, ON, "phai")), 17);
    assert_eq!(c.take_events(), vec![Event::AdapterAdded(0)]);
}

#[test]
fn scanning_until_told_to_stop() {
    let mut c = ready(Options::quiet(), OFF);
    assert!(matches!(c.scan(0, true, 10), Err(Error::Status(Status::NOT_POWERED))));
    c.feed(&packet(ev::NEW_SETTINGS, 0, &ON.to_le_bytes()), 11);
    c.scan(0, true, 12).unwrap();
    c.scan(0, true, 12).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x23, 0x00, 0x00, 0x00, 0x01, 0x00, 0x07]], "classic and LE, once");
    c.feed(&cc(0, op::START_DISCOVERY, 0, &[7]), 13);
    c.feed(&packet(ev::DISCOVERING, 0, &[7, 1]), 13);
    assert!(c.adapter(0).unwrap().scanning);
    assert_eq!(c.take_events(), vec![Event::AdapterChanged(0), Event::Scanning(0, true)]);
    // the kernel ends its look; still wanted, so looked again a moment later
    c.feed(&packet(ev::DISCOVERING, 0, &[7, 0]), 1000);
    assert_eq!(c.take_events(), vec![Event::Scanning(0, false)]);
    assert_eq!(c.next_deadline(), Some(1000 + RESCAN_DELAY));
    c.tick(1000 + RESCAN_DELAY - 1);
    assert!(outs(&mut c).is_empty());
    c.tick(1000 + RESCAN_DELAY);
    assert_eq!(opcodes(&outs(&mut c)), [op::START_DISCOVERY]);
    // another program's scan holds the adapter: Busy, tried again
    c.feed(&cs(0, op::START_DISCOVERY, 0x0a), 2100);
    assert!(c.take_events().is_empty());
    c.tick(2100 + RESCAN_DELAY);
    assert_eq!(opcodes(&outs(&mut c)), [op::START_DISCOVERY]);
    c.feed(&cc(0, op::START_DISCOVERY, 0, &[7]), 3200);
    c.scan(0, false, 3300).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x24, 0x00, 0x00, 0x00, 0x01, 0x00, 0x07]]);
    c.feed(&packet(ev::DISCOVERING, 0, &[7, 0]), 3301);
    c.tick(10_000);
    assert!(outs(&mut c).is_empty(), "not wanted: not looked again");
    // turned off while the start is on its way: stopped as soon as it starts
    c.scan(0, true, 20_000).unwrap();
    c.scan(0, false, 20_001).unwrap();
    outs(&mut c);
    c.feed(&cc(0, op::START_DISCOVERY, 0, &[7]), 20_002);
    assert_eq!(opcodes(&outs(&mut c)), [op::STOP_DISCOVERY]);
    // a scan the kernel refuses is said
    let mut c = ready(Options::quiet(), ON);
    c.scan(0, true, 1).unwrap();
    c.feed(&cs(0, op::START_DISCOVERY, 0x0b), 2);
    assert_eq!(c.take_events(), vec![Event::Failed(0, Action::Scan, Status::REJECTED)]);
}

#[test]
fn an_le_only_adapter_scans_le_only() {
    let mut c = ready(Options::quiet(), Settings::LE | Settings::POWERED);
    c.scan(0, true, 1).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x23, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06]]);
    let mut c = ready(Options::quiet(), Settings::POWERED);
    assert!(matches!(c.scan(0, true, 1), Err(Error::Status(Status::NOT_SUPPORTED))));
}

#[test]
fn powering_off_ends_scans_and_connections() {
    let mut c = ready(Options::quiet(), ON);
    c.scan(0, true, 1).unwrap();
    c.feed(&cc(0, op::START_DISCOVERY, 0, &[7]), 2);
    outs(&mut c);
    c.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, DEV, 0, &[0, 0, 0, 0, 0, 0]), 3);
    assert!(c.device(0, dev()).unwrap().connected);
    c.take_events();
    c.power(0, false, 4).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]]);
    c.feed(&cc(0, op::SET_POWERED, 0, &OFF.to_le_bytes()), 5);
    assert!(!c.device(0, dev()).unwrap().connected);
    assert!(!c.adapter(0).unwrap().scanning);
    assert_eq!(c.take_events(), vec![Event::Scanning(0, false), Event::DeviceChanged(0, dev()), Event::AdapterChanged(0)]);
    c.tick(100_000);
    assert!(outs(&mut c).is_empty(), "no rescan while off");
}

// ---- the core: devices ----

#[test]
fn a_device_with_no_name_shows_its_kind_and_address() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&found(0, DEV, 0, -55, 0, &[4, 0x0D, 0x80, 0x25, 0x00]), 5);
    let d = c.device(0, dev()).unwrap();
    assert_eq!(d.kind, Kind::Mouse);
    assert_eq!(d.label(), "Mouse (00:1A:7D:DA:71:13)");
    assert_eq!(d.label_th(), "เมาส์ (00:1A:7D:DA:71:13)");
    assert_eq!((d.rssi, d.signal_th(), d.last_seen, d.address_type()), (Some(-55), Some("สัญญาณดีมาก"), 5, AddressType::BrEdr));
    // RSSI 127: not measured, the last one kept
    c.feed(&found(0, DEV, 0, 127, 0, &[]), 6);
    assert_eq!(c.device(0, dev()).unwrap().rssi, Some(-55));
    assert_eq!(c.device(0, dev()).unwrap().kind, Kind::Mouse, "a packet without the class wipes nothing");
}

#[test]
fn a_shortened_name_until_the_complete_one_comes() {
    let mut c = ready(Options::quiet(), ON);
    // a classic device whose name is not known: the kernel is told to ask for it
    c.feed(&found(0, DEV, 0, -60, 0x01, &[4, 0x08, b'K', b'e', b'y']), 5);
    let d = c.device(0, dev()).unwrap();
    assert_eq!((d.name.as_deref(), d.name_shortened, d.label()), (Some("Key"), true, "Key…".to_string()));
    assert_eq!(outs(&mut c), vec![vec![0x25, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x00]], "name not known");
    c.feed(&found(0, DEV, 0, -60, 0x01, &[9, 0x09, b'K', b'e', b'y', b'b', b'o', b'a', b'r', b'd']), 6);
    assert_eq!(c.device(0, dev()).unwrap().label(), "Keyboard");
    assert_eq!(outs(&mut c)[0][13], 1, "name known now");
    c.feed(&found(0, DEV, 0, -60, 0, &[4, 0x08, b'K', b'e', b'y']), 7);
    assert_eq!(c.device(0, dev()).unwrap().label(), "Keyboard", "a complete name is not replaced by a shortened one");
}

#[test]
fn thousands_of_devices_kept_to_a_bound_paired_ones_never_dropped() {
    let mut opts = Options::quiet();
    opts.max_devices = 512;
    let mut c = ready(opts, ON);
    // a paired one heard first (the oldest)
    c.feed(&found(0, DEV, 0, -40, 0, &[]), 1);
    c.feed(&link_key_ev(1, DEV), 1);
    c.take_events();
    let mut e = vec![];
    for i in 0..5000u32 {
        let b = i.to_le_bytes();
        c.feed(&found(0, [b[0], b[1], b[2], 0x99, 0x88, 0x77], 1, -70, 0, &[]), 10 + i as u64);
        if i % 1000 == 999 {
            e.extend(c.take_events());
        }
    }
    let v = c.devices(0);
    assert_eq!(v.len(), 512);
    assert_eq!(v[0].address, dev(), "paired, first, kept");
    // the newest are kept
    assert!(c.device(0, Address([0x87, 0x13, 0, 0x99, 0x88, 0x77])).is_some(), "the last one");
    assert!(c.device(0, Address([0, 0, 0, 0x99, 0x88, 0x77])).is_none(), "the first gone");
    assert_eq!(e.iter().filter(|e| matches!(e, Event::DeviceFound(..))).count(), 5000);
    assert_eq!(e.iter().filter(|e| matches!(e, Event::DeviceGone(..))).count(), 5000 - 511);
    // one address heard a thousand times: one entry, one event per batch
    for _ in 0..1000 {
        c.feed(&found(0, DEV, 0, -41, 0, &[]), 9000);
    }
    assert_eq!(c.take_events(), vec![Event::DeviceChanged(0, dev())]);
    assert_eq!(c.devices(0).len(), 512);
}

#[test]
fn events_a_page_never_takes_are_bounded_and_questions_kept() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&addr_ev(ev::USER_PASSKEY_REQUEST, 0, DEV, 0, &[]), 1);
    for _ in 0..(MAX_EVENTS * 2) {
        c.feed(&packet(ev::CONTROLLER_ERROR, 0, &[0x42]), 2);
    }
    let e = c.take_events();
    assert_eq!(e.len(), MAX_EVENTS);
    assert!(matches!(e[0], Event::Request(0, Request::Passkey { .. })), "{:?}", e[0]);
}

#[test]
fn two_adapters_keep_their_own_devices() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&packet(ev::INDEX_ADDED, 1, &[]), 5);
    outs(&mut c);
    c.feed(&cc(1, op::READ_INFO, 0, &info(HCI1, ALL, ON, "usb")), 6);
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 7);
    c.feed(&found(1, HCI0, 1, -50, 0, &[]), 7);
    assert_eq!(c.devices(0).iter().map(|d| d.address).collect::<Vec<_>>(), [dev()]);
    assert_eq!(c.devices(1).iter().map(|d| d.address).collect::<Vec<_>>(), [Address(HCI0)]);
    c.feed(&packet(ev::INDEX_REMOVED, 1, &[]), 8);
    assert_eq!(c.devices(0).len(), 1, "the other adapter's devices stay");
}

#[test]
fn connections_found_at_start_and_as_they_come() {
    let mut c = Core::new(Options::quiet(), 0);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[1, 0, 0, 0]), 1);
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, ON, "phai")), 2);
    let mut p = vec![1, 0];
    p.extend_from_slice(&DEV);
    p.push(0);
    c.feed(&cc(0, op::GET_CONNECTIONS, 0, &p), 3);
    assert!(c.device(0, dev()).unwrap().connected);
    c.take_events();
    c.feed(&addr_ev(ev::DEVICE_DISCONNECTED, 0, DEV, 0, &[1]), 4);
    assert_eq!(c.take_events(), vec![Event::Disconnected(0, dev(), Reason(1)), Event::DeviceChanged(0, dev())]);
    assert!(Reason(1).thai().contains("สัญญาณ"));
    assert!(matches!(c.disconnect(0, dev(), 5), Err(Error::Status(Status::NOT_CONNECTED))));
    // Device Connected carries its EIR: a name for a device never scanned
    c.feed(&addr_ev(ev::DEVICE_CONNECTED, 0, HCI1, 1, &[0, 0, 0, 0, 5, 0, 4, 0x09, b'P', b'e', b'n']), 6);
    assert_eq!(c.device(0, Address(HCI1)).unwrap().label(), "Pen");
    c.disconnect(0, Address(HCI1), 7).unwrap();
    assert_eq!(outs(&mut c).last().unwrap(), &vec![0x14, 0x00, 0x00, 0x00, 0x07, 0x00, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x01]);
}

// ---- the core: pairing ----

#[test]
fn pairing_with_a_number_to_compare_and_keys_kept() {
    let root = temp("pair");
    let mut opts = Options::quiet();
    opts.store = Some(root.clone());
    let mut c = ready(opts, ON);
    assert!(matches!(c.pair(0, dev(), 10), Err(Error::UnknownDevice(_))));
    c.feed(&found(0, DEV, 0, -50, 0, &[6, 0x09, b'P', b'h', b'o', b'n', b'e', 4, 0x0D, 0x0c, 0x02, 0x5a]), 11);
    outs(&mut c);
    c.take_events();
    c.pair(0, dev(), 12).unwrap();
    c.pair(0, dev(), 12).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x19, 0x00, 0x00, 0x00, 0x08, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x04]], "asked once");
    assert!(c.device(0, dev()).unwrap().pairing);
    c.feed(&addr_ev(ev::USER_CONFIRM_REQUEST, 0, DEV, 0, &[0, 0x40, 0xe2, 0x01, 0x00]), 13);
    let r = Request::Confirm { address: dev(), passkey: 123456, just_works: false };
    assert_eq!(c.take_events(), vec![Event::DeviceChanged(0, dev()), Event::Request(0, r.clone())]);
    assert_eq!(r.thai("Phone"), "Phone แสดงเลข 123456 ตรงกับเลขนี้หรือไม่");
    assert!(matches!(c.passkey(0, dev(), Some(1), 14), Err(Error::NotAsked(_))), "a confirmation, not a passkey");
    c.confirm(0, dev(), true, 14).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x1c, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]]);
    assert!(matches!(c.confirm(0, dev(), true, 14), Err(Error::NotAsked(_))), "answered once");
    c.feed(&cc(0, op::USER_CONFIRM_REPLY, 0, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 15);
    c.feed(&link_key_ev(1, DEV), 16);
    c.feed(&cc(0, op::PAIR_DEVICE, 0, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 17);
    let e = c.take_events();
    assert!(e.contains(&Event::RequestClosed(0, dev())));
    assert!(e.contains(&Event::Paired(0, dev())));
    let d = c.device(0, dev()).unwrap();
    assert_eq!((d.paired, d.saved, d.pairing), (true, true, false));
    // on disk, with what a person saw
    let text = std::fs::read_to_string(root.join("06-05-04-03-02-01").join("00-1A-7D-DA-71-13")).unwrap();
    assert!(text.contains("name = Phone\n") && text.contains("class = 0x5a020c\n") && text.contains("link_key = bredr 5 aaaa"), "{text}");
    // a key the kernel says not to keep (no bonding) is not written
    c.feed(&found(0, HCI1, 0, -50, 0, &[]), 18);
    c.feed(&link_key_ev(0, HCI1), 18);
    assert!(!root.join("06-05-04-03-02-01").join("16-15-14-13-12-11").exists());
    let d = c.device(0, Address(HCI1)).unwrap();
    assert_eq!((d.paired, d.saved), (true, false));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn just_works_is_accepted_when_asked_here_and_asked_when_it_comes_from_outside() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 1);
    c.pair(0, dev(), 2).unwrap();
    outs(&mut c);
    c.take_events();
    c.feed(&addr_ev(ev::USER_CONFIRM_REQUEST, 0, DEV, 0, &[1, 0, 0, 0, 0]), 3);
    assert_eq!(opcodes(&outs(&mut c)), [op::USER_CONFIRM_REPLY]);
    assert!(c.take_events().iter().all(|e| !matches!(e, Event::Request(..))));
    c.feed(&cc(0, op::PAIR_DEVICE, 0, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 3);
    assert!(c.take_events().contains(&Event::Paired(0, dev())));
    // a device that asks by itself
    c.feed(&addr_ev(ev::USER_CONFIRM_REQUEST, 0, HCI1, 0, &[1, 0, 0, 0, 0]), 4);
    assert!(outs(&mut c).is_empty());
    let e = c.take_events();
    assert!(e.contains(&Event::Request(0, Request::Confirm { address: Address(HCI1), passkey: 0, just_works: true })), "{e:?}");
    assert!(c.device(0, Address(HCI1)).is_some(), "in the table, to show its name");
    // nobody answers: refused when the time is up, and its dialog closed
    c.tick(4 + ASK_TIMEOUT);
    assert_eq!(outs(&mut c), vec![vec![0x1d, 0x00, 0x00, 0x00, 0x07, 0x00, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x00]]);
    assert!(c.take_events().contains(&Event::RequestClosed(0, Address(HCI1))));
    assert!(!c.device(0, Address(HCI1)).unwrap().pairing);
}

#[test]
fn pairing_refused_or_failing_is_said() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 1);
    c.pair(0, dev(), 2).unwrap();
    c.feed(&addr_ev(ev::AUTH_FAILED, 0, DEV, 0, &[0x05]), 3);
    c.feed(&cc(0, op::PAIR_DEVICE, 0x05, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 3);
    let e = c.take_events();
    assert_eq!(e.iter().filter(|e| matches!(e, Event::PairFailed(0, _, Status::AUTH_FAILED))).count(), 1, "said once: {e:?}");
    assert!(!c.device(0, dev()).unwrap().pairing && !c.device(0, dev()).unwrap().paired);
    assert_eq!(Status::AUTH_FAILED.thai(), "จับคู่ไม่สำเร็จ รหัสไม่ตรงกันหรืออุปกรณ์ปฏิเสธ");
    // the device out of reach: Connect Failed is part of the pairing's answer, not news alone
    c.pair(0, dev(), 4).unwrap();
    c.feed(&addr_ev(ev::CONNECT_FAILED, 0, DEV, 0, &[0x04]), 5);
    c.feed(&cs(0, op::PAIR_DEVICE, 0x04), 5);
    assert_eq!(c.take_events().iter().filter(|e| matches!(e, Event::PairFailed(..) | Event::ConnectFailed(..))).count(), 1);
    // already paired is paired
    c.pair(0, dev(), 6).unwrap();
    c.feed(&cc(0, op::PAIR_DEVICE, 0x13, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 7);
    assert!(c.take_events().contains(&Event::Paired(0, dev())));
}

#[test]
fn a_pairing_that_hangs_is_cancelled() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 1);
    c.pair(0, dev(), 100).unwrap();
    outs(&mut c);
    c.take_events();
    assert_eq!(c.next_deadline(), Some(100 + PAIR_TIMEOUT));
    c.tick(100 + PAIR_TIMEOUT);
    assert_eq!(outs(&mut c), vec![vec![0x1a, 0x00, 0x00, 0x00, 0x07, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]]);
    assert_eq!(c.take_events(), vec![Event::PairFailed(0, dev(), Status::TIMEOUT), Event::DeviceChanged(0, dev())]);
    // the kernel's late answer (cancelled) is not said twice
    c.feed(&cc(0, op::PAIR_DEVICE, 0x10, &[0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00]), 100 + PAIR_TIMEOUT + 5);
    assert!(c.take_events().iter().all(|e| !matches!(e, Event::PairFailed(..))));
    // a question extends the wait while the person types
    c.pair(0, dev(), 200_000).unwrap();
    c.feed(&addr_ev(ev::USER_PASSKEY_REQUEST, 0, DEV, 0, &[]), 250_000);
    c.tick(200_000 + PAIR_TIMEOUT);
    assert!(c.take_events().iter().all(|e| !matches!(e, Event::PairFailed(..))));
}

#[test]
fn passkeys_and_pins_checked_before_they_go() {
    let mut c = ready(Options::quiet(), ON);
    c.feed(&addr_ev(ev::USER_PASSKEY_REQUEST, 0, DEV, 2, &[]), 1);
    assert!(matches!(c.passkey(0, dev(), Some(1_000_000), 2), Err(Error::Invalid(_))));
    c.passkey(0, dev(), Some(123456), 2).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x1e, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x02, 0x40, 0xe2, 0x01, 0x00]]);
    c.feed(&addr_ev(ev::PIN_CODE_REQUEST, 0, DEV, 0, &[1]), 3);
    assert!(matches!(c.pin(0, dev(), Some("0000"), 4), Err(Error::Invalid(_))), "a secure PIN is 16 digits");
    assert!(matches!(c.pin(0, dev(), Some(""), 4), Err(Error::Invalid(_))));
    c.pin(0, dev(), Some("1234567890123456"), 4).unwrap();
    assert_eq!(outs(&mut c)[0][13], 16);
    c.feed(&addr_ev(ev::PIN_CODE_REQUEST, 0, DEV, 0, &[0]), 5);
    c.pin(0, dev(), None, 6).unwrap();
    assert_eq!(opcodes(&outs(&mut c)), [op::PIN_CODE_NEG_REPLY]);
    // a keyboard: the number to type on it, counted as it is typed
    c.feed(&addr_ev(ev::PASSKEY_NOTIFY, 0, DEV, 0, &[0x2a, 0, 0, 0, 2]), 7);
    let e = c.take_events();
    let r = Request::ShowPasskey { address: dev(), passkey: 42, entered: 2 };
    assert!(e.contains(&Event::Request(0, r.clone())));
    assert_eq!(r.thai("คีย์บอร์ด"), "พิมพ์ 000042 บน คีย์บอร์ด แล้วกด Enter");
}

#[test]
fn a_resolvable_address_becomes_its_identity_after_pairing() {
    let root = temp("irk");
    let mut opts = Options::quiet();
    opts.store = Some(root.clone());
    let mut c = ready(opts, ON);
    let rpa = [0x01, 0x00, 0x00, 0x00, 0x00, 0x4a]; // 4A:00:00:00:00:01, resolvable
    c.feed(&found(0, rpa, 2, -50, 0, &[3, 0x19, 0xc2, 0x03, 4, 0x09, b'M', b'X', b'3']), 1);
    c.pair(0, Address(rpa), 2).unwrap();
    assert_eq!(outs(&mut c).last().unwrap()[12], 2, "paired by its LE random type");
    c.take_events();
    let mut p = vec![1];
    p.extend_from_slice(&rpa);
    p.extend_from_slice(&DEV);
    p.push(1);
    p.extend_from_slice(&[0xCC; 16]);
    c.feed(&packet(ev::NEW_IRK, 0, &p), 3);
    let mut l = vec![1];
    l.extend_from_slice(&DEV);
    l.extend_from_slice(&[0x01, 0x03, 0x00, 0x10, 0, 0]);
    l.extend_from_slice(&[0; 8]);
    l.extend_from_slice(&[0xBB; 16]);
    c.feed(&packet(ev::NEW_LONG_TERM_KEY, 0, &l), 3);
    c.feed(&cc(0, op::PAIR_DEVICE, 0, &[rpa[0], rpa[1], rpa[2], rpa[3], rpa[4], rpa[5], 2]), 4);
    let e = c.take_events();
    assert!(e.contains(&Event::DeviceGone(0, Address(rpa))), "{e:?}");
    assert!(e.contains(&Event::Paired(0, dev())), "{e:?}");
    assert!(c.device(0, Address(rpa)).is_none());
    let d = c.device(0, dev()).unwrap();
    assert_eq!((d.label(), d.kind, d.paired, d.saved, d.pairing), ("MX3".to_string(), Kind::Mouse, true, true, false));
    let r = Store::new(&root).load(Address(HCI0));
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].address, r[0].irk.is_some(), r[0].ltks.len(), r[0].name.as_deref()), (dev(), true, 1, Some("MX3")));
    let _ = std::fs::remove_dir_all(&root);
}

// ---- the core: keys across restarts, forgetting ----

#[test]
fn keys_loaded_at_start_and_the_paired_shown_while_away() {
    let root = temp("load");
    let st = Store::new(&root);
    let adapter = Address(HCI0);
    let mut r = Record::new(dev());
    r.name = Some("หูฟัง".into());
    r.class = Some(0x240404);
    r.link_key = Some(LinkKey { address: dev(), address_type: AddressType::BrEdr, key_type: 5, value: [0xAA; 16], pin_len: 0 });
    st.save(adapter, &r).unwrap();
    let le = Address::parse("C0:00:00:00:00:07").unwrap();
    let mut r2 = Record::new(le);
    r2.ltks.push(LongTermKey { address: le, address_type: AddressType::LeRandom, key_type: 1, initiator: 0, enc_size: 16, ediv: 1, rand: [2; 8], value: [3; 16] });
    // a key the kernel would refuse (and so refuse the whole list): left out
    r2.ltks.push(LongTermKey { address: le, address_type: AddressType::LeRandom, key_type: 1, initiator: 5, enc_size: 16, ediv: 1, rand: [2; 8], value: [3; 16] });
    r2.irk = Some(Irk { address: le, address_type: AddressType::LeRandom, value: [4; 16] });
    st.save(adapter, &r2).unwrap();

    let mut opts = Options::quiet();
    opts.store = Some(root.clone());
    let mut c = Core::new(opts, 0);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[1, 0, 0, 0]), 1);
    outs(&mut c);
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, ON | Settings::SECURE_CONN, "phai")), 2);
    let o = outs(&mut c);
    assert_eq!(opcodes(&o), [op::SET_IO_CAPABILITY, op::LOAD_LINK_KEYS, op::LOAD_LONG_TERM_KEYS, op::LOAD_IRKS, op::GET_CONNECTIONS]);
    let mut want = vec![0x12, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x01, 0x00, 0x13, 0x71, 0xda, 0x7d, 0x1a, 0x00, 0x00, 0x05];
    want.extend_from_slice(&[0xAA; 16]);
    want.push(0);
    assert_eq!(o[1], want);
    assert_eq!(u16::from_le_bytes([o[2][6], o[2][7]]), 1, "one LTK: the refused one left out");
    assert_eq!(o[2].len(), 6 + 2 + 36);
    assert_eq!(o[3].len(), 6 + 2 + 23);
    let v = c.devices(0);
    assert_eq!(v.len(), 2);
    let h = c.device(0, dev()).unwrap();
    assert_eq!((h.label(), h.kind, h.paired, h.saved, h.last_seen, h.address_type()), ("หูฟัง".to_string(), Kind::Headphones, true, true, 0, AddressType::BrEdr));
    assert_eq!(c.device(0, le).unwrap().address_type(), AddressType::LeRandom);
    // a load the kernel refuses is said; an old kernel without IRKs is not
    c.feed(&cs(0, op::LOAD_LINK_KEYS, 0x0d), 3);
    c.feed(&cs(0, op::LOAD_IRKS, 0x01), 3);
    let e = c.take_events();
    assert!(e.contains(&Event::Failed(0, Action::LoadKeys, Status::INVALID_PARAMS)));
    assert!(!e.iter().any(|e| matches!(e, Event::Failed(_, _, Status::UNKNOWN_COMMAND))));

    // forgotten: its file gone, unpaired over each way it was paired, and gone from the list
    // (it is away)
    c.forget(0, le, 4).unwrap();
    assert!(!root.join("06-05-04-03-02-01").join(le.file_name()).exists());
    assert_eq!(outs(&mut c), vec![vec![0x1b, 0x00, 0x00, 0x00, 0x08, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x02, 0x01]]);
    assert_eq!(c.take_events(), vec![Event::Forgotten(0, le), Event::DeviceGone(0, le)]);
    c.feed(&cs(0, op::UNPAIR_DEVICE, 0x06), 5);
    assert!(c.take_events().is_empty(), "not paired in the kernel: nothing to say");
    assert!(matches!(c.forget(0, le, 6), Err(Error::UnknownDevice(_))));
    // one in range stays in the list, unpaired
    c.feed(&found(0, DEV, 0, -50, 0, &[]), 7);
    c.forget(0, dev(), 8).unwrap();
    let d = c.device(0, dev()).unwrap();
    assert_eq!((d.paired, d.saved), (false, false));
    assert!(st.load(adapter).is_empty());
    // another program unpaired one: its keys go here too
    st.save(adapter, &r).unwrap();
    c.feed(&addr_ev(ev::DEVICE_UNPAIRED, 0, DEV, 0, &[]), 9);
    assert!(st.load(adapter).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_adapter_put_back_as_it_was_left() {
    let root = temp("restore");
    let st = Store::new(&root);
    st.save_adapter(Address(HCI0), &keys::AdapterRecord { powered: Some(true), name: Some("ห้องเรียน 1".into()) }).unwrap();
    let mut opts = Options::quiet();
    opts.store = Some(root.clone());
    opts.restore = true;
    opts.bring_up = false;
    let mut c = Core::new(opts, 0);
    c.feed(&cc(0xffff, op::READ_INDEX_LIST, 0, &[1, 0, 0, 0]), 1);
    outs(&mut c);
    c.feed(&cc(0, op::READ_INFO, 0, &info(HCI0, ALL, OFF, "phai")), 2);
    let o = outs(&mut c);
    assert_eq!(opcodes(&o), [op::LOAD_LINK_KEYS, op::LOAD_LONG_TERM_KEYS, op::LOAD_IRKS, op::GET_CONNECTIONS, op::SET_LOCAL_NAME, op::SET_POWERED]);
    assert_eq!(&o[4][6..6 + "ห้องเรียน 1".len()], "ห้องเรียน 1".as_bytes());
    // the person turns it off: remembered
    c.feed(&cc(0, op::SET_POWERED, 0, &ON.to_le_bytes()), 3);
    c.power(0, false, 4).unwrap();
    c.feed(&cc(0, op::SET_POWERED, 0, &OFF.to_le_bytes()), 5);
    assert_eq!(st.load_adapter(Address(HCI0)).powered, Some(false));
    assert_eq!(st.load_adapter(Address(HCI0)).name.as_deref(), Some("ห้องเรียน 1"));
    let _ = std::fs::remove_dir_all(&root);
}

// ---- the core: rfkill and errors ----

#[test]
fn powering_on_undoes_a_soft_block_and_says_a_hard_one() {
    let sys = temp("power");
    switch(&sys, "rfkill0", "bluetooth", "hci0", 1, 0);
    let mut opts = Options::quiet();
    opts.sys = Some(sys.clone());
    let mut c = ready(opts, OFF);
    assert_eq!(c.blocked(0), Blocked::Soft);
    c.power(0, true, 10).unwrap();
    assert_eq!(std::fs::read_to_string(sys.join("class/rfkill/rfkill0/soft")).unwrap(), "0");
    assert_eq!(outs(&mut c), vec![vec![0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01]]);
    // the adapter lags behind rfkill: tried once more, then said
    c.feed(&cs(0, op::SET_POWERED, 0x12), 11);
    assert!(c.take_events().is_empty());
    c.tick(11 + crate::core::POWER_RETRY_DELAY);
    assert_eq!(opcodes(&outs(&mut c)), [op::SET_POWERED]);
    c.feed(&cs(0, op::SET_POWERED, 0x12), 600);
    assert_eq!(c.take_events(), vec![Event::Failed(0, Action::Power, Status::RFKILLED)]);
    // a switch on the machine: said, nothing sent
    switch(&sys, "rfkill0", "bluetooth", "hci0", 0, 1);
    let e = c.power(0, true, 700).unwrap_err();
    assert!(matches!(e, Error::Blocked(Blocked::Hard)));
    assert_eq!(e.thai(), "บลูทูธถูกปิดด้วยสวิตช์หรือปุ่มบนเครื่อง ให้เปิดสวิตช์นั้นก่อน");
    assert!(outs(&mut c).is_empty());
    let _ = std::fs::remove_dir_all(&sys);
}

#[test]
fn command_errors_named_for_what_was_being_done() {
    let mut c = ready(Options::quiet(), OFF);
    c.set_name(0, "  ", 1).unwrap_err();
    c.set_name(0, "Phai\u{7}PC", 1).unwrap();
    assert_eq!(&outs(&mut c)[0][6..12], b"PhaiPC");
    c.feed(&cs(0, op::SET_LOCAL_NAME, 0x0f), 2);
    let e = c.take_events();
    assert_eq!(e, vec![Event::Failed(0, Action::Name, Status::NOT_POWERED)]);
    assert_eq!((Action::Name.thai(), Status::NOT_POWERED.thai()), ("เปลี่ยนชื่อเครื่องนี้", "บลูทูธปิดอยู่ เปิดบลูทูธก่อน".to_string()));
    // never answered
    c.set_bondable(0, false, 100).unwrap();
    c.tick(100 + COMMAND_TIMEOUT - 1);
    assert!(c.take_events().is_empty());
    c.tick(100 + COMMAND_TIMEOUT);
    assert_eq!(c.take_events(), vec![Event::Failed(0, Action::Bondable, Status::TIMEOUT)]);
    // visible: connectable first; limited needs a time
    assert!(matches!(c.set_discoverable(0, Discoverable::Limited, 0, 200), Err(Error::Invalid(_))));
    outs(&mut c);
    c.set_discoverable(0, Discoverable::General, 120, 200).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01], vec![0x06, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0x78, 0x00]]);
    c.set_discoverable(0, Discoverable::Off, 120, 201).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x06, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00]], "off has no time");
    assert!(matches!(c.set_class(0, 0x20, 0, 202), Err(Error::Invalid(_))));
    c.set_class(0, 0x01, 3, 202).unwrap();
    assert_eq!(outs(&mut c), vec![vec![0x0e, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x0c]]);
    c.feed(&cc(0, op::SET_DEV_CLASS, 0, &[0x0c, 0x01, 0x00]), 203);
    assert_eq!(c.adapter(0).unwrap().class, 0x00010c);
}
