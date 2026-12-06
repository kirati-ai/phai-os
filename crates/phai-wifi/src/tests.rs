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

/// The watcher: phai-dhcp on interfaces without it; iwd again after 3 looks without an interface
/// the kernel has (iwd 3.12's lost radio), not more than once in 30 s, three times at most.
#[test]
fn the_watcher() {
    use crate::{Act, Watch};
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let sys = s(&["wlan0", "wlan1"]);
    let mut w = Watch::default();
    // a new interface with no phai-dhcp: started; iwd has both: nothing more
    assert_eq!(w.look(&sys, Some(&sys), |i| i == "wlan0", 0), vec![Act::Dhcp("wlan1".into())]);
    // iwd lost wlan0: two looks wait, the third restarts it
    let only1 = s(&["wlan1"]);
    assert_eq!(w.look(&sys, Some(&only1), |_| true, 2), vec![]);
    assert_eq!(w.look(&sys, Some(&only1), |_| true, 4), vec![]);
    assert_eq!(w.look(&sys, Some(&only1), |_| true, 6), vec![Act::RestartIwd]);
    // still lost: not again before 30 s have passed
    for t in [8, 10, 12, 14, 34] {
        assert_eq!(w.look(&sys, Some(&only1), |_| true, t), vec![], "{t}");
    }
    assert_eq!(w.look(&sys, Some(&only1), |_| true, 40), vec![Act::RestartIwd]);
    // the third restart is the last for interfaces iwd will not take
    for t in [80, 82, 84, 86] {
        w.look(&sys, Some(&only1), |_| true, t);
    }
    let mut more = 0;
    for t in (88..400).step_by(2) {
        more += w.look(&sys, Some(&only1), |_| true, t).len();
    }
    assert_eq!(more, 0, "three restarts at most");
    // iwd has them all again: the tries start over
    assert_eq!(w.look(&sys, Some(&sys), |_| true, 402), vec![]);
    for t in [404, 406] {
        w.look(&sys, Some(&only1), |_| true, t);
    }
    assert_eq!(w.look(&sys, Some(&only1), |_| true, 408), vec![Act::RestartIwd]);
    // iwd not on the bus (died) with Wi-Fi there: started again after the same wait
    let mut d = Watch::default();
    assert_eq!(d.look(&sys, None, |_| true, 0), vec![]);
    assert_eq!(d.look(&sys, None, |_| true, 2), vec![]);
    assert_eq!(d.look(&sys, None, |_| true, 4), vec![Act::RestartIwd]);
    // no Wi-Fi at all: nothing, iwd there or not
    assert_eq!(Watch::default().look(&[], Some(&[]), |_| false, 0), vec![]);
    let mut n = Watch::default();
    assert!((0..20).all(|t| n.look(&[], None, |_| false, t * 2).is_empty()));
}
