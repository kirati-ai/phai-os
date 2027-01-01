//! What stands in this machine and whether it can be used, as people are told it (the page หน้าสรุปอุปกรณ์), from the kernel's own list
//! `/proc/phai_devices`; and the text a person may copy and send to us, so that the next driver is the one most of them lack.
//!
//! The list's first line is `phai-devices 1`, then `BUS VENDOR:MODEL CLASS KIND STATE DRIVER` a device, `more N` at the end when some are left out.
//!
//! **Numbers and words of our own alone** can get into the text: a device is kept as numbers and as one of the words below, never as what was read.
//!
//! What if: no such file (Linux, a Phai Kernel of before 2027): [`read`] gives none, and nothing is claimed; a kernel newer than this knows other
//! kinds or states: those lines are left alone and counted; the file is huge or not text: 64 KiB of it are read, [`MOST`] devices kept.

/// More than a machine has; the kernel keeps fewer.
pub const MOST: usize = 256;
const LONGEST: usize = 64 * 1024;

macro_rules! words {
    ($(#[$m:meta])* $name:ident { $($v:ident $w:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn of(w: &str) -> Option<$name> {
                match w { $($w => Some($name::$v),)* _ => None }
            }
            /// The list's own word.
            pub fn word(self) -> &'static str {
                match self { $($name::$v => $w),* }
            }
        }
    };
}

words!(Bus { Pci "pci", Usb "usb", Hda "hda", Ps2 "ps2", Acpi "acpi" });
words!(Kind {
    Screen "screen", Disk "disk", Reader "card-reader", Wired "lan", Wifi "wifi", UsbNet "usb-net", Bluetooth "bluetooth", Sound "sound",
    Camera "camera", Keyboard "keyboard", Pointer "pointer", Touchpad "touchpad", TouchScreen "touchscreen", Touch "touch", Pen "pen",
    Game "game", Keys "keys", Usb "usb", System "system", Other "other",
});
words!(
    /// Best first: of two devices of a kind, the machine has what the better one gives.
    State {
        Works "works", Untried "untried", Starting "starting", Spare "spare", NeedsFile "needs-file", Failed "failed", NoDriver "no-driver", System "system",
    }
);

impl State {
    /// It does its work now, tried on a real machine or not.
    pub fn goes(self) -> bool {
        self <= State::Untried
    }

    /// Thai and English.
    pub fn told(self) -> (&'static str, &'static str) {
        match self {
            State::Works => ("ใช้ได้", "Works"),
            State::Untried => ("น่าจะใช้ได้ ลองดูก่อน", "Should work, try it"),
            State::Starting => ("กำลังเริ่ม", "Starting"),
            State::Spare => ("ใช้ได้ ตอนนี้ใช้อีกตัวอยู่", "Works, another is in use"),
            State::NeedsFile => ("ต้องโหลดไฟล์เพิ่ม", "Needs a file"),
            State::Failed => ("เริ่มไม่ได้", "Did not start"),
            State::NoDriver | State::System => ("ยังใช้ไม่ได้", "Not yet supported"),
        }
    }
}

/// Which model it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    /// The maker's number and the model's.
    Pair(u16, u16),
    /// The firmware's name for a part of the board (ACPI 6.1.5): eight capital letters, digits or `-`, the same for every machine of the model.
    Board([u8; 8]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device {
    pub bus: Bus,
    pub id: Option<Id>,
    pub class: Option<u32>,
    pub kind: Kind,
    pub state: State,
}

/// The kinds people know, in the page's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Screen,
    Disk,
    Input,
    Touchpad,
    Sound,
    Wired,
    Wifi,
    Bluetooth,
    Camera,
}

impl Row {
    pub const ALL: [Row; 9] = [Row::Screen, Row::Disk, Row::Input, Row::Touchpad, Row::Sound, Row::Wired, Row::Wifi, Row::Bluetooth, Row::Camera];

    pub fn told(self) -> (&'static str, &'static str) {
        match self {
            Row::Screen => ("จอ", "Screen"),
            Row::Disk => ("ดิสก์", "Disk"),
            Row::Input => ("แป้นพิมพ์และเมาส์", "Keyboard and mouse"),
            Row::Touchpad => ("ทัชแพด", "Touchpad"),
            Row::Sound => ("เสียง", "Sound"),
            Row::Wired => ("สาย LAN", "Wired network"),
            Row::Wifi => ("Wi-Fi", "Wi-Fi"),
            Row::Bluetooth => ("บลูทูธ", "Bluetooth"),
            Row::Camera => ("กล้อง", "Camera"),
        }
    }
}

/// The page's one line at the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ready,
    /// There is another way to the net, or a file would do.
    NoWifi,
    /// Nothing here reaches the net; the rest is there.
    NoNet,
    /// The board hides its disks behind its RAID: a change in its own setup shows them.
    DiskBehindRaid,
    /// Phai's Linux Kernel disc suits this machine better: no disk to install on, or nothing to type with.
    LinuxForDisk,
    LinuxForKeys,
}

impl Verdict {
    /// The disc of the Linux Kernel is the one to take today.
    pub fn take_linux(self) -> bool {
        !matches!(self, Verdict::Ready | Verdict::NoWifi | Verdict::DiskBehindRaid)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct List {
    pub devices: Vec<Device>,
    /// Devices that are there and not in `devices`: left out by the kernel, or told in words this does not know.
    pub more: usize,
}

/// This machine's (`root` is `/`); none where the kernel makes no such list.
pub fn read(root: &std::path::Path) -> Option<List> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(root.join("proc/phai_devices")).ok()?.take(LONGEST as u64).read_to_end(&mut b).ok()?;
    parse(&String::from_utf8_lossy(&b))
}

fn hex(w: &str, digits: usize) -> Option<u32> {
    (w.len() == digits && w.bytes().all(|c| c.is_ascii_hexdigit())).then(|| u32::from_str_radix(w, 16).ok())?
}

fn device(line: &str) -> Option<Device> {
    let w: Vec<&str> = line.split_ascii_whitespace().take(6).collect();
    let [bus, id, class, kind, state, ..] = w[..] else { return None };
    let bus = Bus::of(bus)?;
    let id = match (bus, id) {
        (_, "-") => None,
        (Bus::Acpi, _) => Some(Id::Board(<[u8; 8]>::try_from(id.as_bytes()).ok().filter(|n| n.iter().all(|c| matches!(c, b'A'..=b'Z' | b'0'..=b'9' | b'-')))?)),
        _ => {
            let (v, m) = id.split_once(':')?;
            Some(Id::Pair(hex(v, 4)? as u16, hex(m, 4)? as u16))
        }
    };
    let class = if class == "-" { None } else { Some(hex(class, 6)?) };
    Some(Device { bus, id, class, kind: Kind::of(kind)?, state: State::of(state)? })
}

pub fn parse(text: &str) -> Option<List> {
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "phai-devices 1" {
        return None;
    }
    let mut l = List::default();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        if let Some(n) = line.strip_prefix("more ") {
            l.more = l.more.saturating_add(n.trim().parse().unwrap_or(0));
        } else if let Some(d) = device(line).filter(|_| l.devices.len() < MOST) {
            l.devices.push(d);
        } else {
            l.more = l.more.saturating_add(1);
        }
    }
    Some(l)
}

impl List {
    fn best(&self, is: impl Fn(&Device) -> bool) -> Option<State> {
        self.devices.iter().filter(|d| is(d)).map(|d| d.state).min()
    }

    /// How a row stands; none: the machine has no such thing.
    pub fn row(&self, r: Row) -> Option<State> {
        let kind = |k: Kind| self.best(|d| d.kind == k);
        match r {
            Row::Screen => kind(Kind::Screen),
            // The stick this runs from is a disk too, and none to install on.
            Row::Disk => self.best(|d| d.kind == Kind::Disk && d.bus != Bus::Usb),
            // Both are needed: the worse of the two. A notebook's pad does for a mouse.
            Row::Input => {
                let points = self.best(|d| matches!(d.kind, Kind::Pointer | Kind::Touchpad | Kind::TouchScreen));
                match (kind(Kind::Keyboard), points) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                }
            }
            Row::Touchpad => self.best(|d| matches!(d.kind, Kind::Touchpad | Kind::Touch)),
            Row::Sound => kind(Kind::Sound),
            Row::Wired => self.best(|d| matches!(d.kind, Kind::Wired | Kind::UsbNet)),
            Row::Wifi => kind(Kind::Wifi),
            Row::Bluetooth => kind(Kind::Bluetooth),
            Row::Camera => kind(Kind::Camera),
        }
    }

    pub fn verdict(&self) -> Verdict {
        let goes = |r: Row| self.row(r).is_some_and(|s| s.goes() || s == State::Spare || s == State::Starting);
        if !goes(Row::Disk) {
            // Class 01h 04h: a RAID controller, Intel's VMD among them.
            let raid = self.devices.iter().any(|d| d.bus == Bus::Pci && !d.state.goes() && d.class.is_some_and(|c| c >> 8 == 0x0104));
            return if raid { Verdict::DiskBehindRaid } else { Verdict::LinuxForDisk };
        }
        if !self.best(|d| d.kind == Kind::Keyboard).is_some_and(State::goes) {
            return Verdict::LinuxForKeys;
        }
        match (goes(Row::Wifi), goes(Row::Wired), self.row(Row::Wifi)) {
            // A PC without Wi-Fi lacks nothing.
            (true, _, _) | (false, true, None) => Verdict::Ready,
            (false, true, Some(_)) | (false, false, Some(State::NeedsFile)) => Verdict::NoWifi,
            (false, false, _) => Verdict::NoNet,
        }
    }

    /// All that is sent, shown whole before a person sends it: the system's version and each device's numbers, kind and state. The chips of the board
    /// that need no driver are left out: they help nobody and tell more of which machine it is.
    pub fn to_send(&self, version: &str) -> String {
        // A version as Phai's are written (1.5.6, 1.5.6-alpha), or none at all: not a way in for anything else.
        let (n, stage) = version.split_once('-').unwrap_or((version, "alpha"));
        let sound = version.len() <= 24 && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit() || c == b'.') && ["alpha", "beta", "rc"].contains(&stage);
        let mut t = format!("phai-list 1 {}\n", if sound { version } else { "-" });
        for d in self.devices.iter().filter(|d| d.state != State::System) {
            let id = match d.id {
                None => "-".into(),
                Some(Id::Pair(v, m)) => format!("{v:04x}:{m:04x}"),
                Some(Id::Board(n)) => n.iter().map(|&c| c as char).collect(),
            };
            let class = d.class.map_or("-".into(), |c| format!("{c:06x}"));
            t += &format!("{} {id} {class} {} {}\n", d.bus.word(), d.kind.word(), d.state.word());
        }
        if self.more > 0 {
            t += &format!("more {}\n", self.more);
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC: &str = "phai-devices 1\npci 8086:4682 030000 screen works firmware-screen\npci 1cc1:648a 010802 disk works phai-nvme\n\
        pci 10ec:8168 020000 lan untried phai-r8168\nusb a69c:5721 - wifi works phai-aic\nhda 10ec:0897 - sound works phai-hda\n\
        usb 2a7a:95a7 - keyboard works phai-hid\nusb 10c4:0005 - pointer works phai-hid\npci 8086:7a04 060100 system system -\n";

    fn with(drop: &[&str], add: &str) -> List {
        let kept: Vec<&str> = PC.lines().filter(|l| !drop.iter().any(|d| l.contains(d))).collect();
        parse(&format!("{}\n{add}", kept.join("\n"))).unwrap()
    }

    #[test]
    fn a_machine_that_is_ready() {
        let l = parse(PC).unwrap();
        assert_eq!((l.devices.len(), l.more, l.verdict()), (8, 0, Verdict::Ready));
        assert_eq!(l.row(Row::Wired), Some(State::Untried));
        assert_eq!((l.row(Row::Input), l.row(Row::Camera), l.row(Row::Touchpad)), (Some(State::Works), None, None));
    }

    #[test]
    fn what_is_missing_is_what_is_said() {
        let v = |drop: &[&str], add: &str| with(drop, add).verdict();
        // The stick alone is no disk to install on.
        assert_eq!(v(&["disk"], "usb 0781:5581 - disk works phai-usb-disk\n"), Verdict::LinuxForDisk);
        assert_eq!(v(&["disk"], "pci 8086:a77f 010400 other no-driver -\n"), Verdict::DiskBehindRaid);
        assert_eq!(v(&["disk"], "pci 1cc1:648a 010802 disk failed phai-nvme\n"), Verdict::LinuxForDisk);
        // A second disk that failed does not hide the one that works.
        assert_eq!(v(&[], "pci 8086:2922 010601 disk failed phai-ahci\n"), Verdict::Ready);
        assert_eq!(v(&["keyboard"], ""), Verdict::LinuxForKeys);
        assert_eq!(v(&["wifi"], ""), Verdict::Ready);
        assert_eq!(v(&["wifi"], "pci 8086:7af0 028000 wifi no-driver -\n"), Verdict::NoWifi);
        assert_eq!(v(&["wifi", "lan"], "pci 8086:3166 028000 wifi needs-file phai-iwm\n"), Verdict::NoWifi);
        assert_eq!(v(&["wifi", "lan"], "pci 8086:7af0 028000 wifi no-driver -\n"), Verdict::NoNet);
        assert_eq!(v(&["wifi", "lan"], ""), Verdict::NoNet);
        assert!(Verdict::NoNet.take_linux() && Verdict::LinuxForDisk.take_linux() && !Verdict::NoWifi.take_linux() && !Verdict::DiskBehindRaid.take_linux());
    }

    #[test]
    fn a_keyboard_without_a_mouse_is_not_called_whole() {
        let l = with(&["pointer"], "acpi ELAN0412 - touch no-driver -\nacpi Anong-PC1 - touch no-driver -\n");
        assert!(l.more == 1 && l.to_send("1.6").contains("\nacpi ELAN0412 - touch no-driver\n"));
        assert_eq!((l.row(Row::Input), l.row(Row::Touchpad)), (Some(State::Works), Some(State::NoDriver)));
        assert_eq!(with(&["pointer"], "usb 1234:0001 - pointer failed phai-hid\n").row(Row::Input), Some(State::Failed));
    }

    /// What we do not know is counted, never guessed; what is not the list is none.
    #[test]
    fn odd_lists() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("phai-devices 2\npci 8086:4682 030000 screen works x\n"), None);
        let l = parse("phai-devices 1\npci 8086:4682 030000 hologram works x\npci 80:4682 030000 screen works x\nshort\n\npci 8086:4682 030000 screen works x y z\nmore 7\nmore x\n").unwrap();
        assert_eq!((l.devices.len(), l.more), (1, 10));
        let many = format!("phai-devices 1\n{}", "pci 8086:4682 030000 screen works x\n".repeat(MOST + 5));
        assert_eq!(parse(&many).map(|l| (l.devices.len(), l.more)), Some((MOST, 5)));
        for n in 0..PC.len() {
            if let Some(cut) = PC.get(..n) {
                let _ = parse(cut).map(|l| (l.verdict(), l.to_send("1.5.6")));
            }
        }
    }

    /// Whatever stands in the list, no name, address or serial number goes into what a person sends.
    #[test]
    fn nothing_personal_is_sent() {
        let card = ["00", "11", "22", "33", "44", "55"].join(":");
        let l = with(&[], &format!("usb 05ac:12a8 - usb-net works Anong's-phone {card} SN12345678\nusb Anong:Home - wifi works x\npci 8086:4682 030000 somsri works x\nusb 05ac:12a8 SN9999 disk works x\n"));
        let t = l.to_send("1.5.6 somsri@home\n203.0.113.9/<b>\u{e01}");
        assert_eq!(t.lines().next(), Some("phai-list 1 -"));
        assert!(l.to_send("1.5.6-alpha").starts_with("phai-list 1 1.5.6-alpha\n") && l.to_send("1.6").starts_with("phai-list 1 1.6\n"));
        for bad in ["Anong", "00:11", "SN", "SN9999", "Home", "phai-hid", "060100", "@", "<"] {
            assert!(!t.contains(bad), "{bad} in\n{t}");
        }
        assert!(t.contains("usb 05ac:12a8 - usb-net works\n") && t.ends_with("more 3\n"));
        let word = |w: &str| Bus::of(w).is_some() || Kind::of(w).is_some() || State::of(w).is_some() || w == "-";
        for line in t.lines().skip(1).filter(|l| !l.starts_with("more ")) {
            assert!(line.split(' ').all(|w| word(w) || w.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')), "{line}");
        }
    }
}
