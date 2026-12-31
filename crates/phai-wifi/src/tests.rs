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
    assert_eq!(w.look(&sys, &[], Some(&sys), |i| i == "wlan0", 0), vec![Act::Dhcp("wlan1".into())]);
    // iwd lost wlan0: two looks wait, the third restarts it
    let only1 = s(&["wlan1"]);
    assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, 2), vec![]);
    assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, 4), vec![]);
    assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, 6), vec![Act::RestartIwd]);
    // still lost: not again before 30 s have passed
    for t in [8, 10, 12, 14, 34] {
        assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, t), vec![], "{t}");
    }
    assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, 40), vec![Act::RestartIwd]);
    // the third restart is the last for interfaces iwd will not take
    for t in [80, 82, 84, 86] {
        w.look(&sys, &[], Some(&only1), |_| true, t);
    }
    let mut more = 0;
    for t in (88..400).step_by(2) {
        more += w.look(&sys, &[], Some(&only1), |_| true, t).len();
    }
    assert_eq!(more, 0, "three restarts at most");
    // iwd has them all again: the tries start over
    assert_eq!(w.look(&sys, &[], Some(&sys), |_| true, 402), vec![]);
    for t in [404, 406] {
        w.look(&sys, &[], Some(&only1), |_| true, t);
    }
    assert_eq!(w.look(&sys, &[], Some(&only1), |_| true, 408), vec![Act::RestartIwd]);
    // iwd not on the bus (died) with Wi-Fi there: started again after the same wait
    let mut d = Watch::default();
    assert_eq!(d.look(&sys, &[], None, |_| true, 0), vec![]);
    assert_eq!(d.look(&sys, &[], None, |_| true, 2), vec![]);
    assert_eq!(d.look(&sys, &[], None, |_| true, 4), vec![Act::RestartIwd]);
    // no Wi-Fi at all: nothing, iwd there or not
    assert_eq!(Watch::default().look(&[], &[], Some(&[]), |_| false, 0), vec![]);
    let mut n = Watch::default();
    assert!((0..20).all(|t| n.look(&[], &[], None, |_| false, t * 2).is_empty()));
}

/// The cabled cards the watcher keeps an address on: real ones, not Wi-Fi, not in a bridge, not
/// written in /etc/network/interfaces (the Desktop's eth0 is: ifupdown has it).
#[test]
fn the_cabled_cards() {
    use phai_sys::ifaces::{read, Card};
    let card = |name: &str, wireless: bool, device: bool| Card { name: name.into(), mac: String::new(), up: false, link: None, wireless, device };
    let cards = [card("eth0", false, true), card("eth1", false, true), card("wlan0", true, true), card("br0", false, false), card("eth2", false, true), card("veth9", false, false), card("enx001122", false, true), card("eth3", false, true)];
    let file = read("auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\tdhcp-program phai\n\tuse phai-dhcp\n\niface eth3 inet manual\n");
    // eth2 is in br0
    assert_eq!(crate::cabled(&cards, &file, |n| n == "eth2"), ["enx001122", "eth1"]);
    // with no file (unreadable): eth0 too; the watcher then finds ifupdown's phai-dhcp running on it
    assert_eq!(crate::cabled(&cards, &[], |_| false), ["enx001122", "eth0", "eth1", "eth2", "eth3"]);
    assert!(crate::cabled(&[], &file, |_| false).is_empty());
}

/// A cabled card plugged in after boot gets phai-dhcp beside the Wi-Fi ones; one whose client dies
/// at once is started again only after 30 s; a card taken out is forgotten.
#[test]
fn the_watcher_with_cables() {
    use crate::{Act, Watch};
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut w = Watch::default();
    let wifi = s(&["wlan0"]);
    assert_eq!(w.look(&wifi, &[], Some(&wifi), |_| true, 0), vec![]);
    let wired = s(&["eth1"]);
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 2), vec![Act::Dhcp("eth1".into())]);
    // its client did not stay: not again until 30 s after the start
    for t in [4, 6, 20, 31] {
        assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", t), vec![], "{t}");
    }
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 32), vec![Act::Dhcp("eth1".into())]);
    // taken out, then in again: started at once
    assert_eq!(w.look(&wifi, &[], Some(&wifi), |_| true, 34), vec![]);
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 36), vec![Act::Dhcp("eth1".into())]);
    // out and in again between two looks: the name stays, the kernel's number does not
    let n = |k: u32| vec![("wlan0".to_string(), 3), ("eth1".to_string(), k)];
    w.numbers(n(5));
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 38), vec![]);
    w.numbers(n(6));
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 40), vec![Act::Dhcp("eth1".into())]);
    w.numbers(n(6));
    assert_eq!(w.look(&wifi, &wired, Some(&wifi), |i| i == "wlan0", 42), vec![], "the same card: only after 30 s");
    // no Wi-Fi at all (a desktop PC): cables alone, iwd never restarted for them
    let mut w = Watch::default();
    let two = s(&["eth0", "eth1"]);
    assert_eq!(w.look(&[], &two, None, |_| false, 0), vec![Act::Dhcp("eth0".into()), Act::Dhcp("eth1".into())]);
    for t in (2..120).step_by(2) {
        assert!(w.look(&[], &two, None, |_| true, t).is_empty(), "{t}");
    }
}

/// Everything this crate says of a network or a failure has its English.
#[test]
fn its_words_in_english() {
    let thai = |t: &str| t.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
    for kind in ["open", "psk", "8021x", "wep", "new"] {
        for (dbm, connected, known) in [(Some(-40), true, None), (Some(-65), false, Some("k".to_string())), (Some(-70), false, None), (Some(-90), false, None), (None, true, None)] {
            let n = Net { kind: kind.into(), dbm, connected, known, ..Net::default() };
            assert!(!thai(&english(&net_words(&n))), "{}", english(&net_words(&n)));
        }
    }
    for last in ["Password", "Broken", "Failed", "NoAgent", "NotSupported", "Aborted", "Busy", "NotFound", "AlreadyConnected", "NotAvailable", "ServiceUnknown", "AccessDenied", "Other"] {
        let e = Error::Remote { name: format!("net.connman.iwd.{last}"), message: String::new() };
        assert!(!thai(&english(&error_words(&e))), "{last}");
    }
    for e in [Error::Io("not in time".into()), Error::Io("x".into())] {
        assert!(!thai(&english(&error_words(&e))));
    }
    assert_eq!(english("บ้าน"), "บ้าน");
}
