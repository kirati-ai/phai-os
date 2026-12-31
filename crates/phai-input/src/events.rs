//! Input events as the kernel's evdev gives them (linux/input.h, linux/input-event-codes.h): the
//! record, the device kinds and what a device is from its bits, read on any computer (the device
//! files themselves are in [`crate::evdev`], on Unix).

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const EV_ABS: u16 = 3;
/// Switches (linux/input-event-codes.h): a laptop's lid, a tablet's mode.
pub const EV_SW: u16 = 5;
/// The lid: 1 closed, 0 open.
pub const SW_LID: u16 = 0;
/// The sound's keys (a laptop's Fn+F1 to F3).
pub const KEY_MUTE: u16 = 113;
pub const KEY_VOLUMEDOWN: u16 = 114;
pub const KEY_VOLUMEUP: u16 = 115;
/// The light of the screen, and every radio off or on: many laptops tell of these by a device of their own, not by the keyboard.
pub const KEY_BRIGHTNESSDOWN: u16 = 224;
pub const KEY_BRIGHTNESSUP: u16 = 225;
pub const KEY_RFKILL: u16 = 247;
/// The key with a magnifying glass, where it is a key of its own.
pub const KEY_SEARCH: u16 = 217;
/// The key with two screens, where the firmware tells of it.
pub const KEY_SWITCHVIDEOMODE: u16 = 227;
/// The power button, and the sleep keys some keyboards and machines have.
pub const KEY_POWER: u16 = 116;
pub const KEY_SLEEP: u16 = 142;
pub const KEY_SUSPEND: u16 = 205;
pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const REL_WHEEL: u16 = 8;
pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;

/// One event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// Events from the bytes of a read (whole 24-byte records).
pub fn parse(bytes: &[u8]) -> Vec<Event> {
    bytes
        .chunks_exact(24)
        .map(|r| Event { kind: u16::from_ne_bytes([r[16], r[17]]), code: u16::from_ne_bytes([r[18], r[19]]), value: i32::from_ne_bytes([r[20], r[21], r[22], r[23]]) })
        .collect()
}

/// Events from the bytes of a read, each with the microsecond the kernel says it happened at.
pub fn parse_timed(bytes: &[u8]) -> Vec<(u64, Event)> {
    let word = |r: &[u8], at: usize| u64::from_ne_bytes(r[at..at + 8].try_into().unwrap_or_default());
    bytes.chunks_exact(24).zip(parse(bytes)).map(|(r, e)| (word(r, 0).saturating_mul(1_000_000).saturating_add(word(r, 8)), e)).collect()
}

/// What several devices said since they were last read, in the order it happened, each with its device's place in `read`. A program
/// kept busy for a moment finds a press of the mouse and the keys typed after it waiting together: read one device after the other, the
/// keys would come first and go to what was there before the press. Each device's own order is always kept, whatever its clock says (a
/// clock set back, or an event with no time).
pub fn in_order(read: Vec<Vec<(u64, Event)>>) -> Vec<(usize, Event)> {
    let mut all: Vec<(u64, usize, Event)> = Vec::with_capacity(read.iter().map(Vec::len).sum());
    for (n, evs) in read.into_iter().enumerate() {
        let mut last = 0;
        for (t, e) in evs {
            last = t.max(last);
            all.push((last, n, e));
        }
    }
    all.sort_by_key(|&(t, ..)| t);
    all.into_iter().map(|(_, n, e)| (n, e)).collect()
}

/// What kind of device it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    /// A mouse that moves by steps.
    Mouse,
    /// A pointer that says where it is (VirtualBox's mouse integration, touch screens, tablets),
    /// with each axis's range.
    Absolute { x: (i32, i32), y: (i32, i32) },
    /// A laptop's touchpad (INPUT_PROP_POINTER and BTN_TOOL_FINGER): its finger moves the pointer
    /// by how far it goes, not to where it is ([`crate::touchpad`]).
    Touchpad { x: (i32, i32), y: (i32, i32) },
    /// A lid switch (the ACPI "Lid Switch"): EV_SW events with SW_LID.
    Lid,
    /// A device of power keys alone (the ACPI "Power Button" and "Sleep Button"): KEY_POWER,
    /// KEY_SLEEP or KEY_SUSPEND and no letters.
    PowerKeys,
    /// A laptop's keys under Fn that its firmware tells of ("Video Bus", "Laptop Hot Keys"): the light, the radios; no letters.
    HotKeys,
    Other,
}

pub(crate) fn bit(bits: &[u8], n: usize) -> bool {
    bits.get(n / 8).is_some_and(|b| b & (1 << (n % 8)) != 0)
}

/// What a device is from what EVIOCGBIT and EVIOCGPROP say (`ev` its event types, `keys` its keys,
/// `sw` its switches, `props` its properties); an axis's range is 0..0 here, read by the caller.
/// A lid is a lid even when the same device has keys; a keyboard with a power key stays a
/// keyboard (its power key is read there too); a device of power keys alone is [`Kind::PowerKeys`].
pub fn kind_of(ev: &[u8], keys: &[u8], sw: &[u8], props: &[u8]) -> Kind {
    let none = (0, 0);
    if bit(ev, EV_SW as usize) && bit(sw, SW_LID as usize) {
        Kind::Lid
    } else if bit(ev, EV_ABS as usize) && bit(keys, crate::touchpad::BTN_TOOL_FINGER as usize) && bit(props, 0) && !bit(props, 1) {
        Kind::Touchpad { x: none, y: none }
    } else if bit(ev, EV_ABS as usize) && bit(keys, crate::BTN_LEFT as usize) {
        Kind::Absolute { x: none, y: none }
    } else if bit(ev, EV_REL as usize) && bit(keys, crate::BTN_LEFT as usize) {
        Kind::Mouse
    } else if bit(ev, EV_KEY as usize) && bit(keys, 30) && bit(keys, 57) {
        Kind::Keyboard
    } else if bit(ev, EV_KEY as usize) && [KEY_POWER, KEY_SLEEP, KEY_SUSPEND].iter().any(|&k| bit(keys, k as usize)) {
        Kind::PowerKeys
    } else if bit(ev, EV_KEY as usize) && [KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP, KEY_RFKILL].iter().any(|&k| bit(keys, k as usize)) {
        Kind::HotKeys
    } else {
        Kind::Other
    }
}

/// What a power key's event asks: (the key, pressed). Repeats (value 2) and releases are not presses.
pub fn power_press(e: &Event) -> Option<u16> {
    (e.kind == EV_KEY && e.value == 1 && [KEY_POWER, KEY_SLEEP, KEY_SUSPEND].contains(&e.code)).then_some(e.code)
}

/// A lid's event: Some(true) closed, Some(false) opened.
pub fn lid_event(e: &Event) -> Option<bool> {
    (e.kind == EV_SW && e.code == SW_LID).then_some(e.value != 0)
}
