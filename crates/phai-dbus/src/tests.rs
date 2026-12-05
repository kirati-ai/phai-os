//! Checked against the D-Bus Specification's marshalling rules, byte by byte, and against
//! messages dbus-daemon (the reference bus) sent (tests/daemon/, saved on Alpine 2026-12-06).

use crate::message::*;
use crate::value::*;
use crate::*;

fn bytes(v: &Value) -> Vec<u8> {
    let mut w = Writer::default();
    w.put(v);
    w.buf
}

fn back(sig: &str, b: &[u8]) -> Result<Value, Error> {
    let mut r = Reader::new(b, true);
    let v = r.take(sig)?;
    assert_eq!(r.p, b.len(), "all of it read");
    Ok(v)
}

#[test]
fn values_lie_as_the_specification_says() {
    // a string: its length, its bytes, a NUL
    assert_eq!(bytes(&Value::str("hello")), [5, 0, 0, 0, b'h', b'e', b'l', b'l', b'o', 0]);
    // a struct aligns to 8, and its u64 to 8 after the byte
    assert_eq!(bytes(&Value::Struct(vec![Value::U8(1), Value::U64(2)])), [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
    // an array's length does not count the padding to its first element
    assert_eq!(bytes(&Value::Array("t".into(), vec![Value::U64(7)])), [8, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    // an empty array of structs still pads to 8
    assert_eq!(bytes(&Value::Array("(yy)".into(), vec![])), [0; 8]);
    // a variant: its signature (one byte of length), then the value aligned
    assert_eq!(bytes(&Value::Variant(Box::new(Value::U32(5)))), [1, b'u', 0, 0, 5, 0, 0, 0]);
    // a boolean is four bytes; a signature has a one-byte length
    assert_eq!(bytes(&Value::Bool(true)), [1, 0, 0, 0]);
    assert_eq!(bytes(&Value::Sig("a{sv}".into())), [5, b'a', b'{', b's', b'v', b'}', 0]);
    // big-endian reads the same values
    let mut r = Reader::new(&[0, 0, 0, 5, b'h', b'e', b'l', b'l', b'o', 0], false);
    assert_eq!(r.take("s"), Ok(Value::str("hello")));
}

#[test]
fn signatures_are_cut_into_complete_types() {
    assert_eq!(split("sa{sv}(on)ay").unwrap(), ["s", "a{sv}", "(on)", "ay"]);
    assert_eq!(split("a{oa{sa{sv}}}").unwrap(), ["a{oa{sa{sv}}}"]);
    for bad in ["a", "(", "()", "{sv}", "a{vs}", "a{sss}", "z", "(s"] {
        assert!(split(bad).is_err(), "{bad}");
    }
    let deep = format!("{}y", "a".repeat(70));
    assert!(split(&deep).is_err(), "too deep");
    assert!(valid_path("/") && valid_path("/net/connman/iwd/0/4") && !valid_path("/a/") && !valid_path("a") && !valid_path("/a-b"));
}

#[test]
fn what_is_written_reads_back() {
    // iwd's GetManagedObjects: a{oa{sa{sv}}}
    let props = Value::dict_sv(vec![("Name", Value::str("บ้านไผ่")), ("Connected", Value::Bool(true)), ("Strength", Value::I16(-6200)), ("Seen", Value::U64(1 << 40))]);
    let ifaces = Value::Array("{sa{sv}}".into(), vec![Value::Entry(Box::new(Value::str("net.connman.iwd.Network")), Box::new(props))]);
    let objects = Value::Array("{oa{sa{sv}}}".into(), vec![Value::Entry(Box::new(Value::Path("/net/connman/iwd/0/4/6869_psk".into())), Box::new(ifaces))]);
    assert_eq!(objects.signature(), "a{oa{sa{sv}}}");
    let b = bytes(&objects);
    let v = back("a{oa{sa{sv}}}", &b).unwrap();
    assert_eq!(v, objects);
    let (path, ifs) = v.entries()[0];
    assert_eq!(path, "/net/connman/iwd/0/4/6869_psk");
    let net = ifs.get("net.connman.iwd.Network").unwrap();
    assert_eq!((net.get("Name").and_then(Value::as_str), net.get("Connected").and_then(Value::as_bool), net.get("Strength").and_then(Value::as_i64)), (Some("บ้านไผ่"), Some(true), Some(-6200)));
    // every kind of value
    let all = Value::Struct(vec![Value::U8(9), Value::Bool(false), Value::I16(-2), Value::U16(3), Value::I32(-4), Value::U32(5), Value::I64(-6), Value::U64(7), Value::F64(0.5), Value::str("s"), Value::Path("/o".into()), Value::Sig("g".into()), Value::Fd(1), Value::Array("(on)".into(), vec![Value::Struct(vec![Value::Path("/a".into()), Value::I16(-7000)])])]);
    assert_eq!(back(&all.signature(), &bytes(&all)).unwrap(), all);
}

#[test]
fn a_method_call_as_the_specification_lays_it_out() {
    let mut m = Message::call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", vec![]);
    m.serial = 1;
    let b = m.encode();
    // the fixed start: little-endian, a method call, no flags, version 1, no body, serial 1
    assert_eq!(b[..12], [b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0]);
    // the fields: PATH (o) at 16, INTERFACE at 48, MEMBER at 80, DESTINATION at 96, each a
    // struct aligned to 8; the array's length 109 bytes, then zeros to 128
    assert_eq!(u32::from_le_bytes(b[12..16].try_into().unwrap()), 109);
    assert_eq!(b[16..24], [1, 1, b'o', 0, 21, 0, 0, 0]);
    assert_eq!(&b[24..46], b"/org/freedesktop/DBus\0");
    assert_eq!(b[48..52], [2, 1, b's', 0]);
    assert_eq!(b[80..94], [3, 1, b's', 0, 5, 0, 0, 0, b'H', b'e', b'l', b'l', b'o', 0]);
    assert_eq!(b[96..100], [6, 1, b's', 0]);
    assert_eq!(b.len(), 128);
    assert_eq!(Message::length(&b), Ok(Some(128)));
    assert_eq!(Message::decode(&b), Ok(m));
    // with a body: its signature in field 8, the body after the padding
    let mut c = Message::call("net.connman.iwd", "/net/connman/iwd/0/4", "net.connman.iwd.Station", "ConnectHiddenNetwork", vec![Value::str("ไผ่")]);
    c.serial = 7;
    let b = c.encode();
    let d = Message::decode(&b).unwrap();
    assert_eq!((d.signature(), d.body[0].as_str()), ("s".into(), Some("ไผ่")));
}

#[test]
fn bad_messages_are_refused_never_a_panic() {
    let mut m = Message::call("a.b", "/x", "a.b", "M", vec![Value::str("hello"), Value::Array("y".into(), vec![Value::U8(1); 20])]);
    m.serial = 3;
    let b = m.encode();
    // every shorter piece, and every byte changed, is an error or a message: never a panic
    for n in 0..b.len() {
        assert!(Message::decode(&b[..n]).is_err());
    }
    for i in 0..b.len() {
        for x in [0u8, 1, 0x7f, 0xff] {
            let mut c = b.clone();
            c[i] = x;
            let _ = Message::decode(&c);
        }
    }
    // a boolean that is 2, padding that is not zero, an array longer than its message
    assert!(back("b", &[2, 0, 0, 0]).is_err());
    assert!(back("(yu)", &[1, 9, 0, 0, 5, 0, 0, 0]).is_err());
    assert!(back("ay", &[0xff, 0xff, 0, 0, 1]).is_err());
    assert!(back("s", &[2, 0, 0, 0, b'h', b'i', 1]).is_err(), "no NUL");
    assert!(back("o", &[2, 0, 0, 0, b'/', b'/', 0]).is_err(), "not a path");
    // a variant inside a variant, deeper than allowed
    let mut deep = vec![];
    for _ in 0..80 {
        deep.extend([1, b'v', 0]);
    }
    deep.extend([1, b'y', 0, 7]);
    assert!(back("v", &deep).is_err());
}

#[test]
fn the_bus_address_and_the_login_line() {
    assert_eq!(address_path("unix:path=/run/dbus/system_bus_socket"), Some("/run/dbus/system_bus_socket".into()));
    assert_eq!(address_path("tcp:host=x;unix:path=/tmp/a%20b,guid=123"), Some("/tmp/a b".into()));
    assert_eq!(address_path("unix:abstract=x"), None);
    // EXTERNAL's uid as ASCII digits in hex: root "0" is 30, 1000 is 31303030
    assert_eq!(auth_line(0), "AUTH EXTERNAL 30\r\n");
    assert_eq!(auth_line(1000), "AUTH EXTERNAL 31303030\r\n");
}

/// Messages dbus-daemon itself sent (its reply to Hello, its NameAcquired signal, its reply to
/// ListNames), saved by `examples/ask.rs --save` on Alpine.
#[test]
fn messages_from_dbus_daemon() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/daemon");
    let rd = std::fs::read_dir(dir).expect("tests/daemon");
    let mut n = 0;
    for e in rd.flatten() {
        let b = std::fs::read(e.path()).unwrap();
        let m = Message::decode(&b).unwrap_or_else(|err| panic!("{:?}: {err}", e.path()));
        assert_eq!(m.sender.as_deref(), Some("org.freedesktop.DBus"), "{:?}", e.path());
        // what Phai writes of it reads back the same; its bytes are dbus-daemon's but for the
        // fields' order (the daemon puts SENDER, which it adds, after SIGNATURE: any order is allowed)
        let again = m.encode();
        assert_eq!(again.len(), b.len());
        assert_eq!(Message::decode(&again).as_ref(), Ok(&m), "{:?}", e.path());
        n += 1;
    }
    assert!(n >= 3, "the saved messages are there: {n}");
}
