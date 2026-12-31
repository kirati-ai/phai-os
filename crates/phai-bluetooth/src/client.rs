//! The other side of the control socket (`/run/phai-bluetooth.sock`, [`crate::control`]): the
//! answer and event lines read back, for a settings page that asks the running owner rather than
//! owning Bluetooth itself. Every reader takes any line: a line it does not know, or a word it
//! cannot read, gives None (a newer owner may say more), never a panic.

use crate::{Address, AddressType, Kind};

/// An `adapter` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterLine {
    pub index: u16,
    pub address: Address,
    pub power: bool,
    pub scan: bool,
    pub visible: bool,
    pub connectable: bool,
    /// `no`, `soft` (the airplane switch) or `hard` (a switch on the machine).
    pub rfkill: String,
    pub version: String,
    pub name: String,
}

/// A `device` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceLine {
    pub index: u16,
    pub address: Address,
    pub kind_of_address: AddressType,
    pub kind: Kind,
    pub paired: bool,
    pub saved: bool,
    pub connected: bool,
    /// The input device's state word (`off`, `connecting`, `ready`, `waiting`, `lost`), None for
    /// a device that is not a keyboard, mouse or the like.
    pub input: Option<String>,
    pub battery: Option<u8>,
    pub rssi: Option<i8>,
    /// What the owner calls it (its name, or its kind and address: in English).
    pub label: String,
}

impl DeviceLine {
    /// Its name as a person reads it in Thai: its own name, or (none known) its kind in Thai
    /// with its address, as [`crate::Device::label_th`] says it.
    pub fn label_th(&self) -> String {
        let plain = format!("{} ({})", capital(self.kind.english()), self.address);
        if self.label == plain || self.label.is_empty() {
            format!("{} ({})", self.kind.thai(), self.address)
        } else {
            self.label.clone()
        }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A pairing question, as an `event request` line says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Allow? (no number to compare)
    JustWorks,
    /// Does the device show this number?
    Confirm(u32),
    /// Type the number the device shows.
    Passkey,
    /// Type the device's PIN (16 digits when `secure`).
    Pin { secure: bool },
    /// Type this number on the device; `entered` keys so far.
    Show { passkey: u32, entered: u8 },
}

impl Ask {
    /// The sentence of the question, in Thai or English, with the device's name.
    pub fn words(&self, name: &str, en: bool) -> String {
        match (self, en) {
            (Ask::JustWorks, false) => format!("{name} ขอจับคู่กับเครื่องนี้ อนุญาตหรือไม่"),
            (Ask::JustWorks, true) => format!("{name} asks to pair. Allow?"),
            (Ask::Confirm(_), false) => format!("{name} แสดงเลขนี้หรือไม่"),
            (Ask::Confirm(_), true) => format!("Does {name} show this number?"),
            (Ask::Passkey, false) => format!("พิมพ์เลขที่แสดงบน {name}"),
            (Ask::Passkey, true) => format!("Type the number {name} shows."),
            (Ask::Pin { secure: true }, false) => format!("ใส่ PIN 16 หลักของ {name}"),
            (Ask::Pin { secure: true }, true) => format!("Type {name}'s 16-digit PIN."),
            (Ask::Pin { .. }, false) => format!("ใส่ PIN ของ {name} (มักเป็น 0000 หรือ 1234)"),
            (Ask::Pin { .. }, true) => format!("Type {name}'s PIN (often 0000 or 1234)."),
            (Ask::Show { .. }, false) => format!("พิมพ์เลขนี้บน {name} แล้วกด Enter"),
            (Ask::Show { .. }, true) => format!("Type this number on {name}, then Enter."),
        }
    }

    /// The number to compare or to type on the device, as a person reads it ("482 913"), shown
    /// apart from the sentence, large.
    pub fn number(&self) -> Option<String> {
        let n = match self {
            Ask::Confirm(n) | Ask::Show { passkey: n, .. } => *n,
            _ => return None,
        };
        let d = format!("{:06}", n.min(999_999));
        Some(format!("{} {}", &d[..3], &d[3..]))
    }

    /// The question wants a number or a PIN typed here.
    pub fn typed(&self) -> bool {
        matches!(self, Ask::Passkey | Ask::Pin { .. })
    }

    /// Only told (the device is where it is answered): no yes or no here, only cancel.
    pub fn told(&self) -> bool {
        matches!(self, Ask::Show { .. })
    }
}

/// An `event` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventLine {
    /// The adapters changed (added, removed, turned on or off, scanning or not): ask `list` again.
    Adapters,
    /// A device changed, was found or went (`devices` again); its adapter.
    Devices(u16),
    Request(u16, Address, Ask),
    RequestClosed(u16, Address),
    Paired(u16, Address),
    /// Pairing did not work: the status mgmt gave.
    PairFailed(u16, Address, u8),
    ConnectFailed(u16, Address, u8),
    /// An action did not work: its word (`power`, `scan`, `pair`...) and status.
    Failed(Option<u16>, String, u8),
    KeysNotSaved(u16, Address, String),
    InputFailed(u16, Address, String),
    PairingLost(u16, Address),
    Battery(u16, Address, u8),
    /// The client did not read: N lines dropped (ask everything again).
    Overflow(u64),
    /// Something else this side does not need (input-ready, controller-error...): the device
    /// list is asked again all the same, for a device's state may have moved.
    Other(Option<u16>),
}

fn hci(w: &str) -> Option<u16> {
    w.strip_prefix("hci")?.parse().ok()
}

fn yes(w: &str, key: &str) -> Option<bool> {
    match w.strip_prefix(key)?.strip_prefix('=')? {
        "yes" | "on" => Some(true),
        "no" | "off" => Some(false),
        _ => None,
    }
}

fn value<'a>(w: &'a str, key: &str) -> Option<&'a str> {
    w.strip_prefix(key)?.strip_prefix('=')
}

fn status(w: Option<&str>) -> Option<u8> {
    u8::from_str_radix(w?.strip_prefix("0x")?, 16).ok()
}

/// The text of a `"..."` at the end of a line (with `\"` and `\\`), and the words before it.
pub fn split_quoted(line: &str) -> (Vec<&str>, Option<String>) {
    let Some(q) = line.find('"') else {
        return (line.split(' ').filter(|w| !w.is_empty()).collect(), None);
    };
    let words = line[..q].split(' ').filter(|w| !w.is_empty()).collect();
    let mut out = String::new();
    let mut esc = false;
    for c in line[q + 1..].chars() {
        match (esc, c) {
            (true, c) => {
                out.push(c);
                esc = false;
            }
            (false, '\\') => esc = true,
            (false, '"') => return (words, Some(out)),
            (false, c) => out.push(c),
        }
    }
    // no closing quote: what there is
    (words, Some(out))
}

/// An `adapter hciN ADDR power= scan= visible= connectable= rfkill= version= "name"` line.
pub fn adapter_line(line: &str) -> Option<AdapterLine> {
    let (w, name) = split_quoted(line);
    if w.first() != Some(&"adapter") || w.len() < 9 {
        return None;
    }
    Some(AdapterLine {
        index: hci(w[1])?,
        address: Address::parse(w[2])?,
        power: yes(w[3], "power")?,
        scan: yes(w[4], "scan")?,
        visible: yes(w[5], "visible")?,
        connectable: yes(w[6], "connectable")?,
        rfkill: value(w[7], "rfkill")?.to_string(),
        version: value(w[8], "version")?.to_string(),
        name: name.unwrap_or_default(),
    })
}

fn kind(word: &str) -> Kind {
    Kind::ALL.iter().copied().find(|k| k.english().replace(' ', "-") == word).unwrap_or(Kind::Other)
}

/// A `device hciN ADDR TYPE KIND paired= saved= connected= input= battery= rssi= "label"` line.
pub fn device_line(line: &str) -> Option<DeviceLine> {
    let (w, label) = split_quoted(line);
    if w.first() != Some(&"device") || w.len() < 11 {
        return None;
    }
    let t = match w[3] {
        "bredr" => AddressType::BrEdr,
        "le-public" => AddressType::LePublic,
        "le-random" => AddressType::LeRandom,
        _ => return None,
    };
    let opt = |w: &str, key: &str| value(w, key).filter(|v| *v != "-").map(str::to_string);
    Some(DeviceLine {
        index: hci(w[1])?,
        address: Address::parse(w[2])?,
        kind_of_address: t,
        kind: kind(w[4]),
        paired: yes(w[5], "paired")?,
        saved: yes(w[6], "saved")?,
        connected: yes(w[7], "connected")?,
        input: opt(w[8], "input"),
        battery: opt(w[9], "battery").and_then(|b| b.parse().ok()).map(|b: u8| b.min(100)),
        rssi: opt(w[10], "rssi").and_then(|r| r.parse().ok()),
        label: label.unwrap_or_default(),
    })
}

/// An `event ...` line.
pub fn event_line(line: &str) -> Option<EventLine> {
    let (w, text) = split_quoted(line);
    if w.first() != Some(&"event") || w.len() < 2 {
        return None;
    }
    let at = |i: usize| w.get(i).and_then(|x| hci(x));
    let addr = |i: usize| w.get(i).and_then(|x| Address::parse(x));
    let num = |i: usize| w.get(i).and_then(|x| x.parse::<u32>().ok());
    Some(match w[1] {
        "adapter-added" | "adapter-removed" | "adapter-changed" | "scanning" => EventLine::Adapters,
        "device-found" | "device-changed" | "device-gone" | "connected" | "disconnected" | "forgotten" | "input-ready" | "input-down" => EventLine::Devices(at(2)?),
        "request" => {
            let ask = match *w.get(4)? {
                "confirm-just-works" => Ask::JustWorks,
                "confirm" => Ask::Confirm(num(5)?.min(999_999)),
                "passkey" => Ask::Passkey,
                "pin" => Ask::Pin { secure: false },
                "pin-secure" => Ask::Pin { secure: true },
                "show-passkey" => Ask::Show { passkey: num(5)?.min(999_999), entered: num(6).unwrap_or(0).min(255) as u8 },
                _ => return None,
            };
            EventLine::Request(at(2)?, addr(3)?, ask)
        }
        "request-closed" => EventLine::RequestClosed(at(2)?, addr(3)?),
        "paired" => EventLine::Paired(at(2)?, addr(3)?),
        "pair-failed" => EventLine::PairFailed(at(2)?, addr(3)?, status(w.get(4).copied())?),
        "connect-failed" => EventLine::ConnectFailed(at(2)?, addr(3)?, status(w.get(4).copied())?),
        "failed" => EventLine::Failed(at(2), w.get(3)?.to_string(), status(w.get(4).copied())?),
        "keys-not-saved" => EventLine::KeysNotSaved(at(2)?, addr(3)?, text.unwrap_or_default()),
        "input-failed" => EventLine::InputFailed(at(2)?, addr(3)?, text.unwrap_or_default()),
        "pairing-lost" => EventLine::PairingLost(at(2)?, addr(3)?),
        "battery" => EventLine::Battery(at(2)?, addr(3)?, num(4)?.min(100) as u8),
        "overflow" => EventLine::Overflow(w.get(2)?.parse().ok()?),
        _ => EventLine::Other(at(2)),
    })
}

/// The end of an answer: Ok on `ok`, the code and the words on `error CODE words`, None for a
/// line that is part of the answer (or an event).
pub fn end_line(line: &str) -> Option<Result<(), (String, String)>> {
    if line == "ok" {
        return Some(Ok(()));
    }
    let rest = line.strip_prefix("error ")?;
    let (code, words) = rest.split_once(' ').unwrap_or((rest, ""));
    Some(Err((code.to_string(), words.to_string())))
}

/// An `error CODE` in Thai, for the page's note (`words` is the owner's English, kept for what
/// has no Thai here).
pub fn error_thai(code: &str, words: &str) -> String {
    match code {
        "no-bluetooth" => "เครื่องนี้ไม่มีบลูทูธ หรือยังไม่ได้เปิดใช้".into(),
        "no-adapter" => "ไม่พบตัวรับส่งบลูทูธ".into(),
        "unknown-device" => "ไม่พบอุปกรณ์นี้แล้ว ลองค้นหาใหม่".into(),
        "not-asked" => "อุปกรณ์ไม่ได้ถามแล้ว (หมดเวลา)".into(),
        "blocked" => "บลูทูธถูกปิดด้วยโหมดเครื่องบิน".into(),
        "blocked-hard" => "บลูทูธถูกปิดด้วยสวิตช์บนเครื่อง".into(),
        "not-input" => "อุปกรณ์นี้ไม่ใช่เมาส์ คีย์บอร์ด หรือลำโพง จึงไม่ต้องเชื่อมต่อจากที่นี่".into(),
        "low-energy" => "จับคู่ไว้แบบที่ส่งเสียงไม่ได้ กด ลืม แล้วเปิดโหมดจับคู่ที่ลำโพง จับคู่ใหม่".into(),
        "busy" => "บริการบลูทูธมีผู้ใช้อยู่เต็ม ลองใหม่อีกครั้ง".into(),
        "status" => format!("บลูทูธตอบว่าทำไม่ได้ ({words})"),
        "io" => format!("ติดต่อบลูทูธไม่ได้ ({words})"),
        _ => format!("ทำไม่ได้ ({code} {words})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{event_line as write_event, quote};

    #[test]
    fn adapters_and_devices_read_back() {
        let a = adapter_line("adapter hci0 00:1A:7D:DA:71:13 power=on scan=off visible=no connectable=on rfkill=no version=5.0 \"phai \\\"one\\\"\"").unwrap();
        assert_eq!((a.index, a.power, a.scan, a.visible, a.connectable), (0, true, false, false, true));
        assert_eq!((a.rfkill.as_str(), a.version.as_str(), a.name.as_str()), ("no", "5.0", "phai \"one\""));
        let d = device_line("device hci0 00:1A:7D:DA:71:13 bredr keyboard paired=no saved=no connected=no input=- battery=- rssi=-50 \"Keyboard (00:1A:7D:DA:71:13)\"").unwrap();
        assert_eq!((d.kind, d.paired, d.input.clone(), d.battery, d.rssi), (Kind::Keyboard, false, None, None, Some(-50)));
        assert_eq!(d.label_th(), "คีย์บอร์ด (00:1A:7D:DA:71:13)");
        let d = device_line("device hci1 C0:11:22:33:44:55 le-random game-controller paired=yes saved=yes connected=yes input=ready battery=230 rssi=- \"Pad ไผ่\"").unwrap();
        assert_eq!((d.index, d.kind, d.kind_of_address, d.input.as_deref(), d.battery), (1, Kind::GameController, AddressType::LeRandom, Some("ready"), Some(100)));
        assert_eq!(d.label_th(), "Pad ไผ่");
        // a kind this side does not know is Other; a line cut short or of another kind is none
        assert_eq!(device_line("device hci0 00:1A:7D:DA:71:13 bredr toaster paired=no saved=no connected=no input=- battery=- rssi=- \"x\"").unwrap().kind, Kind::Other);
        for bad in ["device hci0", "device hcix 00:1A:7D:DA:71:13 bredr mouse paired=no saved=no connected=no input=- battery=- rssi=- \"x\"", "adapter hci0 nope power=on scan=off visible=off connectable=on rfkill=no version=5.0 \"\"", "ok", "", "\"", "device \"\\"] {
            assert!(device_line(bad).is_none() && adapter_line(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn events_read_back_as_the_owner_writes_them() {
        use crate::core::{Event, Request};
        use crate::mgmt::Status;
        let a = Address::parse("00:1A:7D:DA:71:13").unwrap();
        let cases = [
            (Event::Request(0, Request::Confirm { address: a, passkey: 42, just_works: false }), EventLine::Request(0, a, Ask::Confirm(42))),
            (Event::Request(0, Request::Confirm { address: a, passkey: 0, just_works: true }), EventLine::Request(0, a, Ask::JustWorks)),
            (Event::Request(2, Request::Pin { address: a, secure: true }), EventLine::Request(2, a, Ask::Pin { secure: true })),
            (Event::Request(0, Request::ShowPasskey { address: a, passkey: 123456, entered: 3 }), EventLine::Request(0, a, Ask::Show { passkey: 123456, entered: 3 })),
            (Event::Paired(0, a), EventLine::Paired(0, a)),
            (Event::PairFailed(0, a, Status(0x05)), EventLine::PairFailed(0, a, 5)),
            (Event::DeviceFound(0, a), EventLine::Devices(0)),
            (Event::AdapterChanged(0), EventLine::Adapters),
            (Event::KeysNotSaved(0, a, "disk \"full\"".into()), EventLine::KeysNotSaved(0, a, "disk \"full\"".into())),
        ];
        for (e, want) in cases {
            assert_eq!(event_line(&write_event(&e)), Some(want), "{}", write_event(&e));
        }
        assert_eq!(event_line("event overflow 12"), Some(EventLine::Overflow(12)));
        assert_eq!(event_line("event something-new hci3 x"), Some(EventLine::Other(Some(3))));
        assert_eq!(event_line("event request hci0 00:1A:7D:DA:71:13 confirm"), None);
        assert_eq!(end_line("ok"), Some(Ok(())));
        assert_eq!(end_line("error no-adapter no adapter"), Some(Err(("no-adapter".into(), "no adapter".into()))));
        assert_eq!(end_line("error busy"), Some(Err(("busy".into(), "".into()))));
        assert_eq!(end_line("adapter hci0"), None);
        assert_eq!(split_quoted(&format!("x {}", quote("a\\b\"c"))).1.as_deref(), Some("a\\b\"c"));
    }

    #[test]
    fn questions_say_what_to_do() {
        assert!(Ask::Passkey.typed() && Ask::Pin { secure: false }.typed() && !Ask::JustWorks.typed());
        assert!(Ask::Show { passkey: 1, entered: 0 }.told());
        assert_eq!(Ask::Confirm(7).words("เมาส์", false), "เมาส์ แสดงเลขนี้หรือไม่");
        assert_eq!(Ask::Confirm(7).number().as_deref(), Some("000 007"));
        assert_eq!(Ask::Show { passkey: 482913, entered: 2 }.number().as_deref(), Some("482 913"));
        assert_eq!(Ask::Passkey.number(), None);
    }
}
