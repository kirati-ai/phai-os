//! Keyboards and mice for Phai Desktop (desktop/docs/plan.md stage 3): the kernel's input events
//! read as its evdev interface defines them (Documentation/input/input.rst, linux/input.h:
//! `evdev`), the keyboard layouts Thai people use (US, Thai Kedmanee and Thai Pattachote, TIS
//! 820-2538) with the Grave key (~) switching between English and Thai, an XKB keymap for Wayland
//! clients made from the same tables (`xkb`), and a virtual mouse and keyboard through uinput for
//! tests (`uinput`).

pub mod events;
#[cfg(unix)]
pub mod evdev;
pub mod touchpad;
#[cfg(unix)]
pub mod uinput;
pub mod xkb;

/// evdev key codes (linux/input-event-codes.h) of the keys that type characters, in rows.
pub const ROWS: [&[u16]; 5] = [
    &[41, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],    // ` 1 2 3 4 5 6 7 8 9 0 - =
    &[16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27], // q w e r t y u i o p [ ]
    &[30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40],     // a s d f g h j k l ; '
    &[43],                                             // \
    &[44, 45, 46, 47, 48, 49, 50, 51, 52, 53],         // z x c v b n m , . /
];

pub const KEY_GRAVE: u16 = 41;
pub const KEY_SPACE: u16 = 57;
pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_RIGHTSHIFT: u16 = 54;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_RIGHTALT: u16 = 100;
pub const KEY_CAPSLOCK: u16 = 58;
pub const KEY_LEFTMETA: u16 = 125;
pub const KEY_ENTER: u16 = 28;
/// The keypad's Enter.
pub const KEY_KPENTER: u16 = 96;
/// The number row's 1 to 9 are 2 to 10, and 0 is 11 (linux/input-event-codes.h), for Win+1..9 and Win+0.
pub const KEY_1: u16 = 2;
pub const KEY_0: u16 = 11;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_ESC: u16 = 1;
pub const KEY_TAB: u16 = 15;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_UP: u16 = 103;
pub const KEY_DOWN: u16 = 108;
pub const KEY_DELETE: u16 = 111;
pub const KEY_HOME: u16 = 102;
pub const KEY_END: u16 = 107;
pub const KEY_PAGEUP: u16 = 104;
pub const KEY_PAGEDOWN: u16 = 109;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

/// A layout: for each row of [`ROWS`], the characters without and with Shift.
pub struct Layout {
    pub name: &'static str,
    /// The name people read (Thai).
    pub thai_name: &'static str,
    rows: [(&'static str, &'static str); 5],
}

pub const US: Layout = Layout {
    name: "us",
    thai_name: "อังกฤษ",
    rows: [("`1234567890-=", "~!@#$%^&*()_+"), ("qwertyuiop[]", "QWERTYUIOP{}"), ("asdfghjkl;'", "ASDFGHJKL:\""), ("\\", "|"), ("zxcvbnm,./", "ZXCVBNM<>?")],
};

/// Kedmanee (TIS 820-2538), checked key by key against xkeyboard-config's `th(basic)`.
pub const KEDMANEE: Layout = Layout {
    name: "th",
    thai_name: "ไทย เกษมณี",
    rows: [
        ("_ๅ/-ภถุึคตจขช", "%+๑๒๓๔ู฿๕๖๗๘๙"),
        ("ๆไำพะัีรนยบล", "๐\"ฎฑธํ๊ณฯญฐ,"),
        ("ฟหกดเ้่าสวง", "ฤฆฏโฌ็๋ษศซ."),
        ("ฃ", "ฅ"),
        ("ผปแอิืทมใฝ", "()ฉฮฺ์?ฒฬฦ"),
    ],
};

/// Pattachote (TIS 820-2538), checked key by key against xkeyboard-config's `th(pat)`.
pub const PATTACHOTE: Layout = Layout {
    name: "th-pat",
    thai_name: "ไทย ปัตตะโชติ",
    rows: [
        ("_=๒๓๔๕ู๗๘๙๐๑๖", "฿+\"/,?ุ_.()-%"),
        ("็ตยอร่ดมวแใฌ", "๊ฤๆญษึฝซถฒฯฦ"),
        ("้ทงกัีานเไข", "๋ธำณ์ืผชโฆฑ"),
        ("ๅ", "ํ"),
        ("บปลหิคสะจพ", "ฎฏฐภฺศฮฟฉฬ"),
    ],
};

impl Layout {
    /// The character a key types, without or with Shift.
    pub fn char(&self, code: u16, shift: bool) -> Option<char> {
        if code == KEY_SPACE {
            return Some(' ');
        }
        for (r, codes) in ROWS.iter().enumerate() {
            if let Some(i) = codes.iter().position(|&c| c == code) {
                let s = if shift { self.rows[r].1 } else { self.rows[r].0 };
                return s.chars().nth(i);
            }
        }
        None
    }

    /// Every key with its two characters.
    pub fn keys(&self) -> Vec<(u16, char, char)> {
        let mut v = Vec::new();
        for (r, codes) in ROWS.iter().enumerate() {
            let (a, b): (Vec<char>, Vec<char>) = (self.rows[r].0.chars().collect(), self.rows[r].1.chars().collect());
            for (i, &c) in codes.iter().enumerate() {
                if let (Some(&x), Some(&y)) = (a.get(i), b.get(i)) {
                    v.push((c, x, y));
                }
            }
        }
        v
    }
}

/// The keyboard as the desktop keeps it: which keys are down, the layout in use, and what the
/// Grave key does (switch English and Thai, as Thai Windows users know it).
pub struct Keyboard {
    pub thai: &'static Layout,
    /// 0: English, 1: Thai.
    pub group: u32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub caps: bool,
    pub meta: bool,
}

/// What a key press means to the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// A character to type.
    Char(char),
    /// The language changed (the new group).
    Switch(u32),
    /// Any other key (evdev code).
    Key(u16),
}

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard { thai: &KEDMANEE, group: 0, shift: false, ctrl: false, alt: false, caps: false, meta: false }
    }
}

impl Keyboard {
    pub fn layout(&self) -> &'static Layout {
        if self.group == 1 { self.thai } else { &US }
    }

    /// A key went down (`pressed`) or up; what it means, if anything.
    pub fn key(&mut self, code: u16, pressed: bool) -> Option<Press> {
        match code {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => self.shift = pressed,
            KEY_LEFTCTRL | KEY_RIGHTCTRL => self.ctrl = pressed,
            KEY_LEFTALT | KEY_RIGHTALT => self.alt = pressed,
            KEY_LEFTMETA => self.meta = pressed,
            KEY_CAPSLOCK if pressed => self.caps = !self.caps,
            KEY_GRAVE if pressed && !self.shift && !self.ctrl && !self.alt => {
                self.group = 1 - self.group;
                return Some(Press::Switch(self.group));
            }
            _ if pressed => {
                if !self.ctrl && !self.alt {
                    let l = self.layout();
                    let letter = l.char(code, false).is_some_and(|c| c.is_ascii_alphabetic());
                    let shift = self.shift ^ (self.caps && letter);
                    if let Some(c) = l.char(code, shift) {
                        return Some(Press::Char(c));
                    }
                }
                return Some(Press::Key(code));
            }
            _ => {}
        }
        None
    }

    /// The XKB modifier masks as the keymap in [`xkb`] numbers them: (depressed, locked).
    pub fn masks(&self) -> (u32, u32) {
        let d = (self.shift as u32) | (self.ctrl as u32) << 2 | (self.alt as u32) << 3 | (self.meta as u32) << 6;
        (d, (self.caps as u32) << 1)
    }
}

/// The digit `c` stands for in a box that takes only digits (a PIN): a digit, a Thai digit
/// (๐-๙), or what a Thai layout's number row types without Shift, by the key's place (Kedmanee's
/// ๅ / - ภ ถ ุ ึ ค ต จ are 1 to 0), so a PIN is typed right whichever layout is on.
pub fn digit_of(c: char) -> Option<char> {
    if c.is_ascii_digit() {
        return Some(c);
    }
    if ('๐'..='๙').contains(&c) {
        return char::from_digit(c as u32 - '๐' as u32, 10);
    }
    for l in [&KEDMANEE, &PATTACHOTE] {
        // the row's keys after ` are 1..9 then 0
        if let Some(i) = l.rows[0].0.chars().skip(1).take(10).position(|k| k == c) {
            return char::from_digit((i as u32 + 1) % 10, 10);
        }
    }
    None
}

#[cfg(test)]
mod tests;
