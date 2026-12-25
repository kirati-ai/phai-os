//! Thai and English. The program is written in Thai; its English is in tables Phai Studio keeps (usb.en.phs the form's,
//! ../phai-usb.en.phs the program's own words, made by `phai-studio --program-words en`). The language is the window's
//! thread's own: the second run writes Thai, and the window turns it as it shows it.

use phai_surface::words;
use std::cell::Cell;

thread_local!(static ENGLISH: Cell<bool> = const { Cell::new(false) });

pub fn english() -> bool {
    ENGLISH.get()
}

pub fn set_english(on: bool) {
    ENGLISH.set(on);
}

/// `s`, written in Thai, in the language now.
pub fn say(s: &str) -> String {
    if !english() || !words::has_thai(s) {
        return s.into();
    }
    words::say_in(Some(words::table_from(include_str!("../phai-usb.en.phs"))), s).to_string()
}

/// Whether the window opens in Thai: Windows itself is in Thai, or the person has said they live in Thailand (many there
/// have Windows in English). Elsewhere English; the button changes it at once.
#[cfg(windows)]
pub fn thai_here() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetUserGeoID(class: u32) -> i32;
    }
    const LANG_THAI: u16 = 0x1e;
    const NATION: u32 = 16;
    const THAILAND: i32 = 227;
    // SAFETY: both take and give plain numbers.
    unsafe { GetUserDefaultUILanguage() & 0x3ff == LANG_THAI || GetUserGeoID(NATION) == THAILAND }
}

#[cfg(not(windows))]
pub fn thai_here() -> bool {
    !std::env::var("LANG").is_ok_and(|l| l.starts_with("en"))
}
