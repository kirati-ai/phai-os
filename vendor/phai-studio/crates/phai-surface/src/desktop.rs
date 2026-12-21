//! The desktop's text size, for programs that follow it (the owner, 2026-12-07, on ใบไผ่: "menubar
//! ลด font size ลงอีก ใช้ font size ของ desktop", "จริงๆ ใน app ก็ควรจะใช้ font size จาก desktop ด้วยนะ").
//!
//! A program calls [`follow`] once at its start: on Windows it reads the size Windows draws its
//! own menus and messages in (9 pt unless the person changed Settings > Accessibility > Text
//! size), and from then on labels, buttons, menus and the ribbon are drawn in that size. A
//! program that does not call it keeps Studio's own sizes, so no other program changes unasked.
//! Phai Desktop's own setting is phai-os's to give ([`set_points`]); until then elsewhere
//! [`follow`] finds nothing and changes nothing.
//!
//! Studio's own sizes were drawn for 9 pt; Phai's Thai face stands taller than Windows' Thai UI
//! face at the same size, so the desktop's 9 pt is drawn at 7/8 of it (a 12 px label at 10.5 px).

use std::cell::Cell;

thread_local! {
    static POINTS: Cell<Option<f32>> = const { Cell::new(None) };
    static FOLLOWED: Cell<bool> = const { Cell::new(false) };
}

/// The size Studio's own sizes were drawn for.
pub const STUDIO_POINTS: f32 = 9.0;

/// Phai's Thai face beside Windows' Thai UI face at the same size.
const FACE: f32 = 0.875;

/// Follows a desktop text size in points (`None`: Studio's own sizes again). Kept between 6 and
/// 36 pt, so an odd setting cannot draw words too small to read or too big for any row.
pub fn set_points(pt: Option<f32>) {
    POINTS.with(|c| c.set(pt.filter(|p| p.is_finite()).map(|p| p.clamp(6.0, 36.0))));
}

/// The desktop's text size being followed, in points.
pub fn points() -> Option<f32> {
    POINTS.with(Cell::get)
}

/// Reads the desktop's text size and follows it; what was found.
pub fn follow() -> Option<f32> {
    let pt = read();
    if pt.is_some() {
        set_points(pt);
        FOLLOWED.with(|c| c.set(true));
    }
    pt
}

/// Whether the program asked to follow the desktop ([`follow`] found its size at least once), so a
/// window may follow it again when the desktop's text size changes while the program runs; a
/// program that never called [`follow`] (or only [`set_points`]) is left as it is.
pub fn followed() -> bool {
    FOLLOWED.with(Cell::get)
}

/// `px` (a size drawn for Studio's 9 pt) at the desktop's size, Phai's face measured: always,
/// whether the desktop is followed or not (the ribbon, made for it).
pub fn text(px: f32) -> f32 {
    px * points().unwrap_or(STUDIO_POINTS) / STUDIO_POINTS * FACE
}

/// `px` at the desktop's size when the program follows it, else `px` as it was.
pub fn or_own(px: f32) -> f32 {
    if points().is_some() {
        text(px)
    } else {
        px
    }
}

/// A length (a row's height, a letter's room) grown or shrunk with [`or_own`]'s words.
pub fn room(n: i32) -> i32 {
    (or_own(n as f32)).round() as i32
}

#[cfg(windows)]
fn read() -> Option<f32> {
    // NONCLIENTMETRICSW (504 bytes with iPaddedBorderWidth): lfMessageFont's lfHeight at byte 408,
    // asked at 96 dpi so the screen's own scale is not counted twice (phai-app scales the window)
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoForDpi(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32, dpi: u32) -> i32;
    }
    const SPI_GETNONCLIENTMETRICS: u32 = 0x29;
    let mut m = [0u32; 126];
    m[0] = 504;
    let ok = unsafe { SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, 504, m.as_mut_ptr().cast(), 0, 96) };
    if ok == 0 {
        return None;
    }
    let height = m[408 / 4] as i32;
    // lfHeight below zero is the letters' own height in pixels; above, the cell's (a little more)
    let px = if height < 0 { -height as f32 } else { height as f32 * 0.85 };
    (px > 0.0).then_some(px * 0.75)
}

#[cfg(not(windows))]
fn read() -> Option<f32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_size_is_followed_only_when_asked() {
        set_points(None);
        // not followed: Studio's own sizes; the ribbon is drawn for the desktop's 9 pt anyway
        assert_eq!((or_own(12.0), room(30)), (12.0, 30));
        assert_eq!(text(12.0), 10.5);
        set_points(Some(9.0));
        assert_eq!((or_own(12.0), room(30)), (10.5, 26));
        // a bigger text size in the settings: everything grows with it
        set_points(Some(13.5));
        assert_eq!(or_own(12.0), 15.75);
        // what if: odd settings are kept readable
        set_points(Some(1.0));
        assert_eq!(points(), Some(6.0));
        set_points(Some(500.0));
        assert_eq!(points(), Some(36.0));
        set_points(Some(f32::NAN));
        assert_eq!(points(), None);
        set_points(None);
    }

    #[cfg(windows)]
    #[test]
    fn following_is_remembered_and_set_points_alone_is_not_following() {
        assert!(!followed());
        set_points(Some(12.0));
        assert!(!followed(), "a size set by hand is not the desktop followed");
        assert!(follow().is_some());
        assert!(followed());
        set_points(None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_says_its_text_size() {
        // every Windows has a message font; its size is a sane one
        let pt = read().expect("Windows' message font");
        assert!((6.0..=36.0).contains(&pt), "{pt}");
    }
}
