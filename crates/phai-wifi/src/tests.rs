use crate::*;

fn dict(pairs: Vec<(&str, Value)>) -> Value {
    Value::dict_sv(pairs)
}

fn object(path: &str, ifaces: Vec<(&str, Value)>) -> Value {
    let i = Value::Array("{sa{sv}}".into(), ifaces.into_iter().map(|(n, p)| Value::Entry(Box::new(Value::str(n)), Box::new(p))).collect());
    Value::Entry(Box::new(Value::Path(path.into())), Box::new(i))
}

/// iwd's objects as its interfaces document them: an adapter, a device with its station, two
/// networks (one joined), a device that is off.
fn objects() -> Value {
    let dev = "/net/connman/iwd/0/4";
    Value::Array(
        "{oa{sa{sv}}}".into(),
        vec![
            object("/net/connman/iwd/0", vec![("net.connman.iwd.Adapter", dict(vec![("Powered", Value::Bool(true)), ("Name", Value::str("phy0"))]))]),
            object(
                dev,
                vec![
                    ("net.connman.iwd.Device", dict(vec![("Name", Value::str("wlan0")), ("Powered", Value::Bool(true)), ("Mode", Value::str("station"))])),
                    ("net.connman.iwd.Station", dict(vec![("State", Value::str("connected")), ("ConnectedNetwork", Value::Path(format!("{dev}/6f6666696365_psk"))), ("Scanning", Value::Bool(false))])),
                ],
            ),
            object(&format!("{dev}/6f6666696365_psk"), vec![("net.connman.iwd.Network", dict(vec![("Name", Value::str("office")), ("Connected", Value::Bool(true)), ("Device", Value::Path(dev.into())), ("Type", Value::str("psk")), ("KnownNetwork", Value::Path("/net/connman/iwd/6f6666696365_psk".into()))]))]),
            object(&format!("{dev}/e0b89a_open"), vec![("net.connman.iwd.Network", dict(vec![("Name", Value::str("ร้านกาแฟ")), ("Connected", Value::Bool(false)), ("Device", Value::Path(dev.into())), ("Type", Value::str("open"))]))]),
            object(&format!("{dev}/686f6d65_psk"), vec![("net.connman.iwd.Network", dict(vec![("Name", Value::str("home")), ("Connected", Value::Bool(false)), ("Device", Value::Path(dev.into())), ("Type", Value::str("psk"))]))]),
            object("/net/connman/iwd/1/9", vec![("net.connman.iwd.Device", dict(vec![("Name", Value::str("wlan1")), ("Powered", Value::Bool(false))]))]),
        ],
    )
}

#[test]
fn devices_and_networks_from_iwds_objects() {
    let (st, mut nets) = read_objects(&objects());
    assert_eq!(st.len(), 2);
    assert_eq!((st[0].iface.as_str(), st[0].state.as_str(), st[0].powered), ("wlan0", "connected", true));
    assert_eq!(st[0].connected.as_deref(), Some("/net/connman/iwd/0/4/6f6666696365_psk"));
    assert_eq!((st[1].iface.as_str(), st[1].state.as_str(), st[1].powered), ("wlan1", "off", false), "off: no Station");
    assert_eq!(nets.len(), 3);
    // GetOrderedNetworks: hundredths of a dBm
    let d = "/net/connman/iwd/0/4";
    let ordered = Value::Array(
        "(on)".into(),
        vec![
            Value::Struct(vec![Value::Path(format!("{d}/686f6d65_psk")), Value::I16(-4500)]),
            Value::Struct(vec![Value::Path(format!("{d}/e0b89a_open")), Value::I16(-8100)]),
            Value::Struct(vec![Value::Path(format!("{d}/6f6666696365_psk")), Value::I16(-6400)]),
        ],
    );
    order(&mut nets, &ordered);
    // the joined one first, then the strongest
    let names: Vec<&str> = nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["office", "home", "ร้านกาแฟ"]);
    assert_eq!(nets.iter().map(|n| n.dbm).collect::<Vec<_>>(), [Some(-64), Some(-45), Some(-81)]);
    assert_eq!(net_words(&nets[0]), "เชื่อมต่อแล้ว · สัญญาณดี · มีรหัสผ่าน");
    assert_eq!(net_words(&nets[1]), "สัญญาณดีมาก · มีรหัสผ่าน");
    assert_eq!(net_words(&nets[2]), "สัญญาณอ่อน · ไม่มีรหัสผ่าน");
}

#[test]
fn profiles_as_iwd_network_5_says() {
    // letters, digits, spaces, '_' and '-' as they are; anything else '=' and hex
    assert_eq!(profile_file("Phai Home_5G-2", "psk"), "Phai Home_5G-2.psk");
    assert_eq!(profile_file("a.b", "psk"), "=612e62.psk");
    assert_eq!(profile_file("บ้าน", "psk"), "=e0b89ae0b989e0b8b2e0b899.psk");
    assert_eq!(profile_file("cafe", "open"), "cafe.open");
    assert_eq!(profile_text("12345678"), Ok("[Security]\nPassphrase=12345678\n".into()));
    assert_eq!(profile_text("รหัสไผ่ยาวพอ"), Ok("[Security]\nPassphrase=รหัสไผ่ยาวพอ\n".into()));
    assert!(profile_text("1234567").is_err());
    assert!(profile_text(&"z".repeat(64)).is_err(), "64 not hex: too long");
    assert!(profile_text("12345678\nAutoConnect=false").is_err(), "one line");
    let key = "0123456789ABCDEF".repeat(4);
    assert_eq!(profile_text(&key), Ok(format!("[Security]\nPreSharedKey={}\n", key.to_lowercase())));
}

#[test]
fn words_for_people() {
    assert_eq!((bars(-40), bars(-65), bars(-70), bars(-90)), (4, 3, 2, 1));
    assert_eq!(state_words("connecting"), "กำลังเชื่อมต่อ…");
    let remote = |n: &str| Error::Remote { name: n.into(), message: String::new() };
    assert_eq!(error_words(&remote("net.connman.iwd.Failed")), "เชื่อมต่อไม่ได้: รหัสผ่านอาจผิด หรือสัญญาณอ่อนเกินไป");
    assert_eq!(error_words(&remote("org.freedesktop.DBus.Error.ServiceUnknown")), "ตัวจัดการ Wi-Fi (iwd) ไม่ได้ทำงาน");
    assert_eq!(error_words(&Error::Io("no answer in time".into())), "เราเตอร์ไม่ตอบ ลองใหม่อีกครั้ง");
}
