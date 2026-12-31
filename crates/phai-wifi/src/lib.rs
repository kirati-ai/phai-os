//! `phai-wifi`: Wi-Fi for Phai Desktop (the owner's laptop has no network socket; 2026-12-06,
//! "Yes, download iwd"). iwd (Alpine's, a C daemon: the temporary path, blueprint 7.1 decision 38)
//! finds the networks and joins them; Phai asks it over D-Bus with phai-dbus, by its documented
//! interfaces (net.connman.iwd: Device, Station, Network, KnownNetwork), and gives a network's
//! password the way iwd.network(5) says: a profile file in /var/lib/iwd, so no agent is needed.
//! The address comes from Phai's own phai-dhcp once the link is up. On Phai Kernel no iwd is needed:
//! the kernel joins by itself, asked through /dev/phai-wifi (`kernel`); `Wifi` is the same for both.

pub use phai_dbus::{Error, Value};

/// iwd's name on the bus.
pub const IWD: &str = "net.connman.iwd";
/// Where iwd keeps its networks' profiles.
pub const STORAGE: &str = "/var/lib/iwd";

/// A Wi-Fi device (iwd's Device, with its Station when it is on).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Station {
    pub path: String,
    /// The interface's name ("wlan0").
    pub iface: String,
    pub powered: bool,
    /// "connected", "disconnected", "connecting", "disconnecting", "roaming"; "off" when the
    /// device is off (no Station then).
    pub state: String,
    /// The network it is on, by its path.
    pub connected: Option<String>,
    pub scanning: bool,
}

/// A network in range.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Net {
    pub path: String,
    pub name: String,
    /// "open", "psk", "8021x" or "wep".
    pub kind: String,
    pub connected: bool,
    /// Its KnownNetwork's path when iwd has its profile.
    pub known: Option<String>,
    pub device: String,
    /// The signal in dBm (GetOrderedNetworks gives it in hundredths).
    pub dbm: Option<i32>,
}

/// The devices and networks in GetManagedObjects' answer (`a{oa{sa{sv}}}`).
pub fn read_objects(objects: &Value) -> (Vec<Station>, Vec<Net>) {
    let mut st = vec![];
    let mut nets = vec![];
    for (path, ifaces) in objects.entries() {
        if let Some(d) = ifaces.get("net.connman.iwd.Device") {
            let s = ifaces.get("net.connman.iwd.Station");
            st.push(Station {
                path: path.to_string(),
                iface: d.get("Name").and_then(Value::as_str).unwrap_or_default().to_string(),
                powered: d.get("Powered").and_then(Value::as_bool).unwrap_or(false),
                state: s.and_then(|s| s.get("State")).and_then(Value::as_str).unwrap_or("off").to_string(),
                connected: s.and_then(|s| s.get("ConnectedNetwork")).and_then(Value::as_str).map(String::from),
                scanning: s.and_then(|s| s.get("Scanning")).and_then(Value::as_bool).unwrap_or(false),
            });
        }
        if let Some(n) = ifaces.get("net.connman.iwd.Network") {
            nets.push(Net {
                path: path.to_string(),
                name: n.get("Name").and_then(Value::as_str).unwrap_or_default().to_string(),
                kind: n.get("Type").and_then(Value::as_str).unwrap_or_default().to_string(),
                connected: n.get("Connected").and_then(Value::as_bool).unwrap_or(false),
                known: n.get("KnownNetwork").and_then(Value::as_str).map(String::from),
                device: n.get("Device").and_then(Value::as_str).unwrap_or_default().to_string(),
                dbm: None,
            });
        }
    }
    st.sort_by(|a, b| a.iface.cmp(&b.iface));
    (st, nets)
}

/// Each network's signal from GetOrderedNetworks (`a(on)`, hundredths of a dBm), then the list in
/// the order a person wants: the one joined first, then the strongest.
pub fn order(nets: &mut [Net], ordered: &Value) {
    for o in ordered.items() {
        if let [p, s] = o.items() {
            if let (Some(p), Some(s)) = (p.as_str(), s.as_i64()) {
                if let Some(n) = nets.iter_mut().find(|n| n.path == p) {
                    n.dbm = Some((s / 100) as i32);
                }
            }
        }
    }
    nets.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.dbm.unwrap_or(-200).cmp(&a.dbm.unwrap_or(-200))).then(a.name.cmp(&b.name)));
}

/// A profile's file name (iwd.network(5)): the name itself when it is only letters and digits
/// (ASCII), spaces, '_' and '-'; otherwise '=' and the name's bytes in lower-case hex. Then the kind.
pub fn profile_file(name: &str, kind: &str) -> String {
    let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'_' || b == b'-');
    let base = if plain { name.to_string() } else { format!("={}", name.bytes().map(|b| format!("{b:02x}")).collect::<String>()) };
    format!("{base}.{kind}")
}

/// A WPA-Personal profile's text: `Passphrase=`, or 64 hex digits as the key itself
/// (`PreSharedKey=`). A passphrase is 8 to 63 characters (IEEE 802.11's ASCII ones; WPA3's may
/// be longer and any UTF-8), on one line.
pub fn profile_text(pass: &str) -> Result<String, &'static str> {
    if pass.chars().any(|c| c.is_control()) {
        return Err("a password is on one line");
    }
    if pass.len() == 64 && pass.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!("[Security]\nPreSharedKey={}\n", pass.to_ascii_lowercase()));
    }
    let n = pass.chars().count();
    if n < 8 {
        return Err("a Wi-Fi password has at least 8 characters");
    }
    if pass.is_ascii() && n > 63 {
        return Err("a Wi-Fi password has at most 63 characters");
    }
    Ok(format!("[Security]\nPassphrase={pass}\n"))
}

/// Bars, 1 to 4, from the signal in dBm.
pub fn bars(dbm: i32) -> u8 {
    match dbm {
        d if d >= -60 => 4,
        d if d >= -67 => 3,
        d if d >= -75 => 2,
        _ => 1,
    }
}

/// The signal in words.
pub fn signal_words(dbm: Option<i32>) -> &'static str {
    match dbm.map(bars) {
        Some(4) => "สัญญาณดีมาก",
        Some(3) => "สัญญาณดี",
        Some(2) => "สัญญาณพอใช้",
        Some(_) => "สัญญาณอ่อน",
        None => "",
    }
}

/// A network's kind in words.
pub fn kind_words(kind: &str) -> &'static str {
    match kind {
        "open" => "ไม่มีรหัสผ่าน",
        "psk" => "มีรหัสผ่าน",
        "8021x" => "ขององค์กร (ยังไม่รองรับ)",
        "wep" => "WEP (เก่า ไม่ปลอดภัย)",
        _ => "",
    }
}

/// A device's state in words.
pub fn state_words(state: &str) -> &'static str {
    match state {
        "connected" => "เชื่อมต่อแล้ว",
        "connecting" => "กำลังเชื่อมต่อ…",
        "disconnecting" => "กำลังตัดการเชื่อมต่อ…",
        "roaming" => "กำลังย้ายไปจุดที่สัญญาณดีกว่า…",
        "off" => "Wi-Fi ปิดอยู่",
        _ => "ยังไม่ได้เชื่อมต่อ",
    }
}

/// A network's second line: joined, its signal, its kind, remembered.
pub fn net_words(n: &Net) -> String {
    let mut w: Vec<&str> = vec![];
    if n.connected {
        w.push("เชื่อมต่อแล้ว");
    }
    w.push(signal_words(n.dbm));
    w.push(kind_words(&n.kind));
    if n.known.is_some() && !n.connected {
        w.push("จำไว้แล้ว");
    }
    w.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// What went wrong, in words a person reads.
pub fn error_words(e: &Error) -> String {
    match e {
        Error::Remote { name, .. } => {
            let last = name.rsplit('.').next().unwrap_or(name);
            match last {
                "Password" => "รหัสผ่านไม่ถูกต้อง ลองพิมพ์ใหม่อีกครั้ง",
                "Broken" => "การ์ด Wi-Fi หยุดทำงาน ลองปิดแล้วเปิด Wi-Fi ใหม่",
                "Failed" | "InvalidFormat" => "เชื่อมต่อไม่ได้: รหัสผ่านอาจผิด หรือสัญญาณอ่อนเกินไป",
                "NoAgent" => "ต้องใส่รหัสผ่านของเครือข่ายนี้ก่อน",
                "NotSupported" => "เครือข่ายแบบนี้เดสก์ท็อปไผ่ยังต่อไม่ได้",
                "Aborted" => "การเชื่อมต่อถูกยกเลิก",
                "Busy" | "InProgress" => "กำลังทำอยู่ รอสักครู่",
                "NotFound" => "ไม่พบเครือข่ายนี้แล้ว ลองค้นหาใหม่",
                "AlreadyConnected" => "เชื่อมต่ออยู่แล้ว",
                "NotAvailable" => "Wi-Fi ปิดอยู่",
                "ServiceUnknown" | "NameHasNoOwner" => "ตัวจัดการ Wi-Fi (iwd) ไม่ได้ทำงาน",
                "AccessDenied" => "ไม่ได้รับอนุญาตให้จัดการ Wi-Fi",
                _ => "เชื่อมต่อไม่ได้",
            }
            .into()
        }
        Error::Io(s) if s.contains("in time") => "เราเตอร์ไม่ตอบ ลองใหม่อีกครั้ง".into(),
        Error::Io(_) => "ระบบ D-Bus ไม่ได้ทำงาน จึงจัดการ Wi-Fi ไม่ได้".into(),
        Error::Wire(_) => "คุยกับตัวจัดการ Wi-Fi ไม่รู้เรื่อง".into(),
    }
}

/// The words of [`net_words`], [`kind_words`] and [`error_words`] in English; words it does not know stay.
pub fn english(words: &str) -> String {
    const ENGLISH: [(&str, &str); 26] = [
        ("สัญญาณดีมาก", "Excellent signal"),
        ("สัญญาณดี", "Good signal"),
        ("สัญญาณพอใช้", "Fair signal"),
        ("สัญญาณอ่อน", "Weak signal"),
        ("ไม่มีรหัสผ่าน", "No password"),
        ("มีรหัสผ่าน", "Password needed"),
        ("ขององค์กร (ยังไม่รองรับ)", "For organizations (not supported yet)"),
        ("WEP (เก่า ไม่ปลอดภัย)", "WEP (old, not safe)"),
        ("เชื่อมต่อแล้ว", "Connected"),
        ("จำไว้แล้ว", "Remembered"),
        ("รหัสผ่านไม่ถูกต้อง ลองพิมพ์ใหม่อีกครั้ง", "The password is not right: type it again"),
        ("การ์ด Wi-Fi หยุดทำงาน ลองปิดแล้วเปิด Wi-Fi ใหม่", "The Wi-Fi card stopped: turn Wi-Fi off and on"),
        ("เชื่อมต่อไม่ได้: รหัสผ่านอาจผิด หรือสัญญาณอ่อนเกินไป", "Could not connect: the password may be wrong, or the signal too weak"),
        ("ต้องใส่รหัสผ่านของเครือข่ายนี้ก่อน", "This network needs its password first"),
        ("เครือข่ายแบบนี้เดสก์ท็อปไผ่ยังต่อไม่ได้", "Phai cannot join this kind of network yet"),
        ("การเชื่อมต่อถูกยกเลิก", "The connection was cancelled"),
        ("กำลังทำอยู่ รอสักครู่", "Working on it, one moment"),
        ("ไม่พบเครือข่ายนี้แล้ว ลองค้นหาใหม่", "This network is gone: look again"),
        ("เชื่อมต่ออยู่แล้ว", "Already connected"),
        ("Wi-Fi ปิดอยู่", "Wi-Fi is off"),
        ("ตัวจัดการ Wi-Fi (iwd) ไม่ได้ทำงาน", "The Wi-Fi manager (iwd) is not running"),
        ("ไม่ได้รับอนุญาตให้จัดการ Wi-Fi", "Not allowed to manage Wi-Fi"),
        ("เชื่อมต่อไม่ได้", "Could not connect"),
        ("เราเตอร์ไม่ตอบ ลองใหม่อีกครั้ง", "The router did not answer: try again"),
        ("ระบบ D-Bus ไม่ได้ทำงาน จึงจัดการ Wi-Fi ไม่ได้", "D-Bus is not running, so Wi-Fi cannot be managed"),
        ("คุยกับตัวจัดการ Wi-Fi ไม่รู้เรื่อง", "The Wi-Fi manager's answer was not understood"),
    ];
    words.split(" · ").map(|w| ENGLISH.iter().find(|(th, _)| *th == w).map_or(w, |(_, en)| *en)).collect::<Vec<_>>().join(" · ")
}

/// The Wi-Fi interfaces (those with /sys/class/net/NAME/wireless).
pub fn wireless_ifaces() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/sys/class/net")
        .map(|rd| rd.flatten().filter(|e| e.path().join("wireless").exists()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The cabled cards Phai's DHCP client keeps an address on, a card plugged in after boot too (the
/// owner, 2026-12-09: "แก้ LAN ของ Desktop"; a Desktop's second card got no address until
/// `phai-dhcp start eth1` was typed): real cards (they have a device: not a bridge, VLAN, tunnel or
/// veth), not Wi-Fi (those are [`wireless_ifaces`]'), not a member of a bridge or bond
/// (`enslaved`: its master has the address), and not named in /etc/network/interfaces (`file`): a
/// card written there is the file's (ifupdown starts phai-dhcp on a `dhcp` one itself, and a
/// `static` or `manual` one must not get a lease on top). Sorted by name.
pub fn cabled(cards: &[phai_sys::ifaces::Card], file: &[phai_sys::ifaces::Stanza], enslaved: impl Fn(&str) -> bool) -> Vec<String> {
    let mut v: Vec<String> = cards.iter().filter(|c| c.device && !c.wireless && !file.iter().any(|s| s.card == c.name) && !enslaved(&c.name)).map(|c| c.name.clone()).collect();
    v.sort();
    v.dedup();
    v
}

/// What `phai-wifi watch` does about the interfaces it sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Phai's DHCP client on an interface that has none running (one plugged in after boot; a
    /// Wi-Fi one or a cabled one).
    Dhcp(String),
    /// iwd again: it lost an interface the kernel has.
    RestartIwd,
}

/// The watcher's memory between looks (one look every 2 s).
#[derive(Debug, Default)]
pub struct Watch {
    /// How many looks in a row each interface was missing from iwd.
    missing: Vec<(String, u32)>,
    /// When iwd was last restarted (seconds) and how many times for the same missing interfaces.
    restarted: Option<u64>,
    tries: u32,
    /// When phai-dhcp was last started on each interface (seconds).
    began: Vec<(String, u64)>,
    /// The kernel's number of each card at the last look.
    numbers: Vec<(String, u32)>,
}

/// The least time between two starts of phai-dhcp on the same interface: one whose client dies
/// at once (a card that fails, a driver that goes) is not started every two seconds for ever.
pub const DHCP_GAP_S: u64 = 30;

/// Looks in a row an interface may be missing from iwd before iwd is restarted (6 s: iwd sets a
/// new radio up in well under a second when it does).
pub const MISSING_LOOKS: u32 = 3;
/// The least time between two restarts of iwd, and how many it gets for the same interfaces
/// before the watcher leaves them (an interface iwd will never take must not restart it for ever).
pub const RESTART_GAP_S: u64 = 30;
pub const RESTART_TRIES: u32 = 3;

impl Watch {
    /// Before a look: the kernel's number of each card. One pulled out and put in again between two looks has the
    /// same name and another number: it is a new card, whose client is started at once.
    pub fn numbers(&mut self, now: Vec<(String, u32)>) {
        self.began.retain(|(b, _)| !self.numbers.iter().any(|(i, n)| i == b && now.iter().any(|(j, m)| j == i && m != n)));
        self.numbers = now;
    }

    /// One look. `sys`: the kernel's Wi-Fi interfaces (`wireless_ifaces`); `wired`: the cabled
    /// cards with no word in /etc/network/interfaces ([`cabled`]); `iwd`: iwd's devices'
    /// interfaces, None when iwd is not on the bus (died: it has none then); `dhcp_running`
    /// whether phai-dhcp runs on an interface; `now` in seconds.
    ///
    /// iwd (3.12) can lose a radio that comes while it runs: the kernel tells of the radio before
    /// its interface, iwd finds "No default interface for wiphy N" and sets up only P2P (seen 3
    /// times in 6 in QEMU with mac80211_hwsim, iwd -d, 2026-12-06). Started again, it takes it.
    pub fn look(&mut self, sys: &[String], wired: &[String], iwd: Option<&[String]>, dhcp_running: impl Fn(&str) -> bool, now: u64) -> Vec<Act> {
        // interfaces gone are forgotten (the list stays as long as the machine's cards)
        self.began.retain(|(i, _)| sys.contains(i) || wired.contains(i));
        let mut acts: Vec<Act> = Vec::new();
        for i in sys.iter().chain(wired) {
            if dhcp_running(i) || acts.contains(&Act::Dhcp(i.clone())) {
                continue;
            }
            if self.began.iter().any(|(b, t)| b == i && now.saturating_sub(*t) < DHCP_GAP_S) {
                continue;
            }
            self.began.retain(|(b, _)| b != i);
            self.began.push((i.clone(), now));
            acts.push(Act::Dhcp(i.clone()));
        }
        // iwd gone from the bus (stopped or died) has no interfaces: with Wi-Fi there, it is
        // started again the same way, after the same wait (at boot iwd comes in well under 6 s)
        let iwd = iwd.unwrap_or(&[]);
        let lost: Vec<&String> = sys.iter().filter(|i| !iwd.contains(i)).collect();
        if lost.is_empty() {
            self.missing.clear();
            self.tries = 0;
            return acts;
        }
        self.missing.retain(|(i, _)| lost.contains(&i));
        for i in &lost {
            match self.missing.iter_mut().find(|(m, _)| m == *i) {
                Some((_, n)) => *n += 1,
                None => self.missing.push(((*i).clone(), 1)),
            }
        }
        let long = self.missing.iter().any(|(_, n)| *n >= MISSING_LOOKS);
        let gap = self.restarted.is_none_or(|t| now.saturating_sub(t) >= RESTART_GAP_S);
        if long && gap && self.tries < RESTART_TRIES {
            acts.push(Act::RestartIwd);
            self.restarted = Some(now);
            self.tries += 1;
            self.missing.clear();
        }
        acts
    }
}

pub mod kernel;

#[cfg(unix)]
mod iwd;
#[cfg(unix)]
use iwd::write_private;
#[cfg(unix)]
pub use iwd::Wifi;

#[cfg(test)]
mod tests;
