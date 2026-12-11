//! What a device is, in a person's words, from what it says of itself: a classic device's Class of
//! Device (Assigned Numbers, "Baseband": major and minor device classes), an LE device's Appearance
//! (Assigned Numbers 2.6: a 10-bit category and a 6-bit subcategory), and failing both, the
//! services it lists.

/// A device's kind, as a settings page groups and draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    GameController,
    Pen,
    Phone,
    Computer,
    Tablet,
    Watch,
    Printer,
    Camera,
    Display,
    Car,
    Other,
}

/// The groups a settings page lists devices under, as Windows does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// Mice, keyboards, pens and game controllers.
    Input,
    Audio,
    Other,
}

impl Group {
    pub fn english(self) -> &'static str {
        match self {
            Group::Input => "Mouse, keyboard & pen",
            Group::Audio => "Audio",
            Group::Other => "Other devices",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Group::Input => "เมาส์ คีย์บอร์ด และปากกา",
            Group::Audio => "เสียง",
            Group::Other => "อุปกรณ์อื่น",
        }
    }
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Headphones,
        Kind::Speaker,
        Kind::Mouse,
        Kind::Keyboard,
        Kind::GameController,
        Kind::Pen,
        Kind::Phone,
        Kind::Computer,
        Kind::Tablet,
        Kind::Watch,
        Kind::Printer,
        Kind::Camera,
        Kind::Display,
        Kind::Car,
        Kind::Other,
    ];

    pub fn english(self) -> &'static str {
        match self {
            Kind::Headphones => "headphones",
            Kind::Speaker => "speaker",
            Kind::Mouse => "mouse",
            Kind::Keyboard => "keyboard",
            Kind::GameController => "game controller",
            Kind::Pen => "pen",
            Kind::Phone => "phone",
            Kind::Computer => "computer",
            Kind::Tablet => "tablet",
            Kind::Watch => "watch",
            Kind::Printer => "printer",
            Kind::Camera => "camera",
            Kind::Display => "display",
            Kind::Car => "car",
            Kind::Other => "device",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Kind::Headphones => "หูฟัง",
            Kind::Speaker => "ลำโพง",
            Kind::Mouse => "เมาส์",
            Kind::Keyboard => "คีย์บอร์ด",
            Kind::GameController => "จอยเกม",
            Kind::Pen => "ปากกา",
            Kind::Phone => "โทรศัพท์",
            Kind::Computer => "คอมพิวเตอร์",
            Kind::Tablet => "แท็บเล็ต",
            Kind::Watch => "นาฬิกา",
            Kind::Printer => "เครื่องพิมพ์",
            Kind::Camera => "กล้อง",
            Kind::Display => "จอภาพ",
            Kind::Car => "รถยนต์",
            Kind::Other => "อุปกรณ์",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Kind::Mouse | Kind::Keyboard | Kind::GameController | Kind::Pen => Group::Input,
            Kind::Headphones | Kind::Speaker | Kind::Car => Group::Audio,
            _ => Group::Other,
        }
    }
}

/// The kind a Class of Device says (Assigned Numbers, Baseband: bits 8-12 the major class, bits
/// 2-7 the minor), None when it says nothing a person would know.
pub fn from_class(cod: u32) -> Option<Kind> {
    let major = (cod >> 8) & 0x1f;
    let minor = (cod >> 2) & 0x3f;
    Some(match major {
        0x01 => match minor {
            // handheld, palm-size, tablet
            4 | 5 | 7 => Kind::Tablet,
            _ => Kind::Computer,
        },
        0x02 => Kind::Phone,
        0x04 => match minor {
            // wearable headset, hands-free, headphones
            1 | 2 | 6 => Kind::Headphones,
            // loudspeaker, portable audio, HiFi
            5 | 7 | 10 => Kind::Speaker,
            8 => Kind::Car,
            // set-top box, video monitor, display and loudspeaker
            9 | 14 | 15 => Kind::Display,
            // VCR, video camera, camcorder, video conferencing
            11 | 12 | 13 | 16 => Kind::Camera,
            18 => Kind::GameController,
            _ => return None,
        },
        // Peripheral: bits 6-7 keyboard and pointing, bits 2-5 the type
        0x05 => match (minor >> 4, minor & 0x0f) {
            // digitizer tablet, digital pen
            (_, 5) | (_, 7) => Kind::Pen,
            // joystick, gamepad
            (_, 1) | (_, 2) => Kind::GameController,
            (1, _) | (3, _) => Kind::Keyboard,
            (2, _) => Kind::Mouse,
            _ => return None,
        },
        // Imaging: bit 4 display, 5 camera, 6 scanner, 7 printer
        0x06 => {
            if cod & 0x80 != 0 {
                Kind::Printer
            } else if cod & 0x20 != 0 {
                Kind::Camera
            } else if cod & 0x10 != 0 {
                Kind::Display
            } else {
                return None;
            }
        }
        0x07 if minor == 1 => Kind::Watch,
        // Toy: controller, game
        0x08 if minor == 4 || minor == 5 => Kind::GameController,
        _ => return None,
    })
}

/// The kind an Appearance says (Assigned Numbers 2.6.2), None when it says nothing a person would
/// know.
pub fn from_appearance(a: u16) -> Option<Kind> {
    let (cat, sub) = (a >> 6, a & 0x3f);
    Some(match cat {
        0x001 => Kind::Phone,
        0x002 => match sub {
            // handheld, palm-size, tablet, detachable
            0x04 | 0x05 | 0x07 | 0x0C => Kind::Tablet,
            _ => Kind::Computer,
        },
        0x003 => Kind::Watch,
        0x005 | 0x028 | 0x02B => Kind::Display,
        // Human Interface Device
        0x00F => match sub {
            0x01 => Kind::Keyboard,
            // mouse, touchpad
            0x02 | 0x09 => Kind::Mouse,
            0x03 | 0x04 => Kind::GameController,
            0x05 | 0x07 => Kind::Pen,
            _ => return None,
        },
        // Audio Sink, AV equipment
        0x021 | 0x027 => Kind::Speaker,
        // Wearable Audio Device, hearing aid
        0x025 | 0x029 => Kind::Headphones,
        0x02A => Kind::GameController,
        // Motorized vehicle: car
        0x023 if sub == 0x01 => Kind::Car,
        _ => return None,
    })
}

/// The kind the listed services say (Assigned Numbers, service class UUIDs).
pub fn from_uuids(uuids: &[u16]) -> Option<Kind> {
    let has = |u: u16| uuids.contains(&u);
    if has(0x111F) || has(0x1112) {
        // the gateway side of hands-free or headset: a phone
        Some(Kind::Phone)
    } else if has(0x1108) || has(0x111E) || has(0x1131) {
        Some(Kind::Headphones)
    } else if has(0x110B) {
        Some(Kind::Speaker)
    } else {
        None
    }
}

/// A device's kind: its appearance first (LE's is finer), then its class, then its services.
pub fn kind(class: Option<u32>, appearance: Option<u16>, uuids: &[u16]) -> Kind {
    appearance.and_then(from_appearance).or_else(|| class.and_then(from_class)).or_else(|| from_uuids(uuids)).unwrap_or(Kind::Other)
}
