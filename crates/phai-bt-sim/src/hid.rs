//! What the pretend devices send: their report descriptors (HID 1.11 6.2.2, boot keyboard and
//! mouse as in Appendix B), keys as HID usages (HID Usage Tables 1.4, chapter 10) and as the
//! Linux input codes the kernel turns them into (linux/input-event-codes.h's numbers, which are
//! the kernel's ABI).

/// A keyboard: modifiers, a reserved byte, six keys; five LEDs out (Appendix B.1). No report id.
pub const KEYBOARD_MAP: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x06, // Usage (Keyboard)
    0xa1, 0x01, // Collection (Application)
    0x05, 0x07, //   Usage Page (Keyboard/Keypad)
    0x19, 0xe0, //   Usage Minimum (Left Control)
    0x29, 0xe7, //   Usage Maximum (Right GUI)
    0x15, 0x00, //   Logical Minimum (0)
    0x25, 0x01, //   Logical Maximum (1)
    0x75, 0x01, //   Report Size (1)
    0x95, 0x08, //   Report Count (8)
    0x81, 0x02, //   Input (Data, Variable, Absolute): the modifiers
    0x95, 0x01, //   Report Count (1)
    0x75, 0x08, //   Report Size (8)
    0x81, 0x01, //   Input (Constant): reserved
    0x95, 0x05, //   Report Count (5)
    0x75, 0x01, //   Report Size (1)
    0x05, 0x08, //   Usage Page (LEDs)
    0x19, 0x01, //   Usage Minimum (Num Lock)
    0x29, 0x05, //   Usage Maximum (Kana)
    0x91, 0x02, //   Output (Data, Variable, Absolute)
    0x95, 0x01, //   Report Count (1)
    0x75, 0x03, //   Report Size (3)
    0x91, 0x01, //   Output (Constant): padding
    0x95, 0x06, //   Report Count (6)
    0x75, 0x08, //   Report Size (8)
    0x15, 0x00, //   Logical Minimum (0)
    0x25, 0x65, //   Logical Maximum (101)
    0x05, 0x07, //   Usage Page (Keyboard/Keypad)
    0x19, 0x00, //   Usage Minimum (0)
    0x29, 0x65, //   Usage Maximum (101)
    0x81, 0x00, //   Input (Data, Array): the keys down
    0xc0, // End Collection
];

/// A mouse: three buttons, X, Y and a wheel, relative (Appendix B.2 with a wheel). No report id.
pub const MOUSE_MAP: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x02, // Usage (Mouse)
    0xa1, 0x01, // Collection (Application)
    0x09, 0x01, //   Usage (Pointer)
    0xa1, 0x00, //   Collection (Physical)
    0x05, 0x09, //     Usage Page (Button)
    0x19, 0x01, //     Usage Minimum (1)
    0x29, 0x03, //     Usage Maximum (3)
    0x15, 0x00, //     Logical Minimum (0)
    0x25, 0x01, //     Logical Maximum (1)
    0x95, 0x03, //     Report Count (3)
    0x75, 0x01, //     Report Size (1)
    0x81, 0x02, //     Input (Data, Variable, Absolute)
    0x95, 0x01, //     Report Count (1)
    0x75, 0x05, //     Report Size (5)
    0x81, 0x03, //     Input (Constant): padding
    0x05, 0x01, //     Usage Page (Generic Desktop)
    0x09, 0x30, //     Usage (X)
    0x09, 0x31, //     Usage (Y)
    0x09, 0x38, //     Usage (Wheel)
    0x15, 0x81, //     Logical Minimum (-127)
    0x25, 0x7f, //     Logical Maximum (127)
    0x75, 0x08, //     Report Size (8)
    0x95, 0x03, //     Report Count (3)
    0x81, 0x06, //     Input (Data, Variable, Relative)
    0xc0, //   End Collection
    0xc0, // End Collection
];

/// The HID usage of a character on a US keyboard and whether it needs Shift.
pub fn usage(c: char) -> Option<(u8, bool)> {
    Some(match c {
        'a'..='z' => (0x04 + (c as u8 - b'a'), false),
        'A'..='Z' => (0x04 + (c as u8 - b'A'), true),
        '1'..='9' => (0x1e + (c as u8 - b'1'), false),
        '0' => (0x27, false),
        '\n' => (0x28, false),
        ' ' => (0x2c, false),
        '-' => (0x2d, false),
        '=' => (0x2e, false),
        '.' => (0x37, false),
        ',' => (0x36, false),
        '/' => (0x38, false),
        _ => return None,
    })
}

/// The Linux key code (KEY_*) the kernel's HID layer gives a keyboard usage: its table is the
/// kernel's ABI, written out here for the characters [`usage`] knows.
pub fn linux_key(usage: u8) -> Option<u16> {
    const LETTERS: [u16; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    Some(match usage {
        0x04..=0x1d => LETTERS[(usage - 0x04) as usize],
        0x1e..=0x26 => 2 + u16::from(usage - 0x1e),
        0x27 => 11,
        0x28 => 28,
        0x2c => 57,
        0x2d => 12,
        0x2e => 13,
        0x36 => 51,
        0x37 => 52,
        0x38 => 53,
        _ => return None,
    })
}

pub const KEY_LEFTSHIFT: u16 = 42;
pub const MOD_LEFT_SHIFT: u8 = 0x02;

/// The input reports that type `text`: each key pressed and released (8 bytes each: modifiers,
/// reserved, six keys). Characters with no key are an error, not skipped.
pub fn type_reports(text: &str) -> Result<Vec<[u8; 8]>, char> {
    let mut v = Vec::new();
    for c in text.chars() {
        let (u, shift) = usage(c).ok_or(c)?;
        let m = if shift { MOD_LEFT_SHIFT } else { 0 };
        v.push([m, 0, u, 0, 0, 0, 0, 0]);
        v.push([0; 8]);
    }
    Ok(v)
}

/// The key codes the kernel should give for `text`, in order (Shift left out).
pub fn expected_keys(text: &str) -> Option<Vec<u16>> {
    text.chars().map(|c| usage(c).and_then(|(u, _)| linux_key(u))).collect()
}

/// A mouse report: buttons, x, y, wheel.
pub fn mouse_report(buttons: u8, dx: i8, dy: i8, wheel: i8) -> [u8; 4] {
    [buttons & 7, dx as u8, dy as u8, wheel as u8]
}
